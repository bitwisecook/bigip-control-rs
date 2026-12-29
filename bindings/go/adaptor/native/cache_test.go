// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"errors"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// cached is a cache of one hour in front of a driver.
func cached(driver native.Driver) native.Driver {
	return native.NewCachedDriver(driver, native.CacheOptions{MaxAge: time.Hour, MaxBytes: 1 << 20})
}

// changeElsewhere is a change by another program, which the caches of this one
// do not see.
func changeElsewhere(t *testing.T, lab *native.FixtureDevice, value int64) {
	t.Helper()
	_, device := openFixture(t, lab)
	commitRatio(t, device, value)
}

func commitRatio(t *testing.T, device *native.Device, value int64) *native.Outcome {
	t.Helper()
	tx := transaction(t, device, "")
	setRatio(t, tx, key(t, device, "ltm/pool", pool), web1, value)
	outcome, err := tx.Commit(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	return outcome
}

func loadPool(t *testing.T, device *native.Device, maxAge time.Duration) *native.View {
	t.Helper()
	options := native.LoadOptions{Keys: []native.Key{key(t, device, "ltm/pool", pool)}}
	view, err := device.LoadKept(context.Background(), options, maxAge)
	if err != nil {
		t.Fatal(err)
	}
	return view
}

func wantRatio(t *testing.T, device *native.Device, maxAge time.Duration, want string) {
	t.Helper()
	wantRatioIn(t, loadPool(t, device, maxAge), key(t, device, "ltm/pool", pool), want)
}

func wantRatioIn(t *testing.T, view *native.View, key native.Key, want string) {
	t.Helper()
	observed, _ := view.Get(key)
	for _, part := range observed.Parts() {
		if part.Name != web1 {
			continue
		}
		if field, _ := part.Observation.Field("ratio"); field.Value.String() != want {
			t.Fatalf("ratio %s, want %s", field.Value, want)
		}
		return
	}
	t.Fatal("the pool has no " + web1)
}

func caches(t *testing.T, device *native.Device) []native.CacheStatus {
	t.Helper()
	found, err := device.Caches()
	if err != nil {
		t.Fatal(err)
	}
	return found
}

func TestAKeptAnswerServesALoad(t *testing.T) {
	lab := fixture(t)
	var calls atomic.Int64
	_, device := open(t, native.Drivers{"east-a": {
		cached(rest(t)(native.Exchange(forward(lab, &calls), true))),
	}}, native.Providers{})
	start := time.Now()
	loadPool(t, device, time.Hour)
	answered, requests := time.Now(), calls.Load()
	changeElsewhere(t, lab, 5)

	view := loadPool(t, device, time.Hour)
	wantRatio(t, device, time.Hour, "2")
	if calls.Load() != requests {
		t.Fatalf("%d requests after %d", calls.Load(), requests)
	}
	if read, ok := view.ReadAt(); !ok || read.Before(start.Add(-time.Millisecond)) || read.After(answered) {
		t.Fatalf("read at %v, not from %v to %v", read, start, answered)
	}
	if found := caches(t, device); len(found) != 1 || found[0].Entries == 0 || found[0].Bytes == 0 ||
		found[0].Hits == 0 || found[0].Misses == 0 || found[0].Writes != 0 {
		t.Fatalf("caches %+v", found)
	}

	// With no age the device answers, and the cache keeps the new answer.
	wantRatio(t, device, 0, "5")
	wantRatio(t, device, time.Hour, "5")
	changeElsewhere(t, lab, 6)
	wantRatio(t, device, time.Hour, "5")
	if err := device.ClearCaches(); err != nil {
		t.Fatal(err)
	}
	if found := caches(t, device); found[0].Entries != 0 {
		t.Fatalf("caches %+v", found)
	}
	wantRatio(t, device, time.Hour, "6")
	_, err := device.LoadKept(context.Background(), native.LoadOptions{Kinds: []string{"ltm/pool"}}, -time.Second)
	expectCode(t, err, "bigip.go.argument")
}

func TestAnEstateLoadWithoutAnAgeIsFresh(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	adaptor, device := open(t, native.Drivers{"east-a": {cached(rest(t)(native.Fixture(lab)))}}, native.Providers{})
	estate, err := adaptor.Estate()
	if err != nil {
		t.Fatal(err)
	}
	options := native.LoadOptions{Keys: []native.Key{key(t, device, "ltm/pool", pool)}}
	want := func(views []native.DeviceView, err error, want string) {
		t.Helper()
		if err != nil || len(views) != 1 || views[0].Err != nil {
			t.Fatalf("views %+v: %v", views, err)
		}
		wantRatioIn(t, views[0].View, options.Keys[0], want)
	}
	views, err := estate.LoadKept(ctx, options, time.Hour)
	want(views, err, "2")
	changeElsewhere(t, lab, 5)
	views, err = estate.LoadKept(ctx, options, time.Hour)
	want(views, err, "2")
	views, err = estate.Load(ctx, options)
	want(views, err, "5")
	_, err = estate.LoadKept(ctx, options, -time.Second)
	expectCode(t, err, "bigip.go.argument")
}

func TestNamesComeFromTheCache(t *testing.T) {
	lab := fixture(t)
	var calls atomic.Int64
	_, device := open(t, native.Drivers{"east-a": {
		cached(rest(t)(native.Exchange(forward(lab, &calls), true))),
	}}, native.Providers{})
	for range 2 {
		names, err := device.NamesKept(context.Background(), "ltm/pool", time.Hour)
		if err != nil || len(names) != 1 || names[0] != key(t, device, "ltm/pool", pool) {
			t.Fatalf("names %v: %v", names, err)
		}
	}
	requests := calls.Load()
	if _, err := device.NamesKept(context.Background(), "ltm/pool", time.Hour); err != nil || calls.Load() != requests {
		t.Fatalf("%d requests after %d: %v", calls.Load(), requests, err)
	}
	if _, err := device.Names(context.Background(), "ltm/pool"); err != nil || calls.Load() == requests {
		t.Fatalf("the device did not answer: %v", err)
	}
}

func TestAWriteNeverUsesAKeptAnswer(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	_, device := open(t, native.Drivers{"east-a": {
		cached(rest(t)(native.Fixture(lab))),
	}}, native.Providers{})
	kept := loadPool(t, device, time.Hour)
	changeElsewhere(t, lab, 5)
	wantRatio(t, device, time.Hour, "2")

	// The value before the change is that of the device, and not the kept one.
	tx := transaction(t, device, "")
	poolKey := key(t, device, "ltm/pool", pool)
	setRatio(t, tx, poolKey, web1, 7)
	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	preview, err := tx.Preview()
	if err != nil {
		t.Fatal(err)
	}
	if before := preview.Changes()[0].Before.String(); before != "5" {
		t.Fatalf("the preview starts from %s", before)
	}

	// An adoption finds that the device changed after the kept view.
	_, err = adopt(device, poolKey, "shop", kept)
	expectCode(t, err, "bigip.adopt.changed")

	// The write empties the cache.
	outcome := commitRatio(t, device, 7)
	wantRatio(t, device, time.Hour, "7")

	// A revert finds a later change by another program, although the cache does not have it.
	changeElsewhere(t, lab, 9)
	wantRatio(t, device, time.Hour, "7")
	if _, err := outcome.Revert(ctx); err == nil {
		t.Fatal("the revert did not see the later change")
	}
	if ratio(t, lab, web1) != 9 {
		t.Fatal("the revert wrote over the later change")
	}
}

func TestARecoveryBehindACacheReadsFromTheDevice(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	var lose atomic.Bool
	exchange := transport.ExchangeFunc(func(ctx context.Context, request *transport.Request) (*transport.Response, error) {
		reply, err := lab.Send(ctx, request)
		if request.Method == "PATCH" && strings.HasPrefix(request.Target, "/mgmt/tm/transaction/") && lose.CompareAndSwap(true, false) {
			return nil, errors.New("the reply is lost")
		}
		return reply, err
	})
	adaptor, device := open(t, native.Drivers{"east-a": {
		cached(rest(t)(native.Exchange(exchange, true))),
	}}, native.Providers{})
	wantRatio(t, device, time.Hour, "2")
	lose.Store(true)
	tx := transaction(t, device, "")
	setRatio(t, tx, key(t, device, "ltm/pool", pool), web1, 4)
	if _, err := tx.Commit(ctx); err == nil || lose.Load() {
		t.Fatalf("expected a lost reply: %v", err)
	}
	runs, err := adaptor.Recover(ctx)
	if err != nil || len(runs) != 1 || runs[0].State != "committed" {
		t.Fatalf("runs %+v: %v", runs, err)
	}
	if found := caches(t, device); found[0].Writes != 0 {
		t.Fatalf("caches %+v", found)
	}
	wantRatio(t, device, time.Hour, "4")
}

func TestCachesAndListsNest(t *testing.T) {
	lab := fixture(t)
	first := rest(t)(native.Fixture(lab))
	second := native.TmshDriver{Connection: connection(t)(native.Fixture(lab))}
	for name, test := range map[string]struct {
		drivers []native.Driver
		caches  int
	}{
		"cache of a list":                 {[]native.Driver{cached(native.NewListDriver(native.Ordered, first, second))}, 1},
		"list of a cache":                 {[]native.Driver{native.NewListDriver(native.Ordered, cached(first), second)}, 1},
		"cache of a list of caches":       {[]native.Driver{cached(native.NewListDriver(native.Ordered, cached(first), cached(second)))}, 3},
		"drivers of an authority, cached": {[]native.Driver{cached(first), second}, 1},
	} {
		t.Run(name, func(t *testing.T) {
			_, device := open(t, native.Drivers{"east-a": test.drivers}, native.Providers{})
			if found := caches(t, device); len(found) != test.caches {
				t.Fatalf("caches %+v", found)
			}
			loadPool(t, device, time.Hour)
			commitRatio(t, device, 11)
			wantRatio(t, device, time.Hour, "11")
			commitRatio(t, device, 12)
			wantRatio(t, device, time.Hour, "12")
		})
	}
}

func TestANameBelongsToARealDriver(t *testing.T) {
	lab := fixture(t)
	over := connection(t)(native.Fixture(lab))
	_, device := open(t, native.Drivers{"east-a": {
		cached(native.RestDriver{Connection: over, Name: "main"}),
	}}, native.Providers{})
	observed, _ := loadPool(t, device, time.Hour).Get(key(t, device, "ltm/pool", pool))
	if observed.Source() != "main" {
		t.Fatalf("source %q", observed.Source())
	}
	for name, test := range map[string]struct {
		driver native.Driver
		code   string
	}{
		"one name for two drivers": {native.NewListDriver(native.Ordered, native.RestDriver{Connection: over}, native.RestDriver{Connection: over}), "bigip.adaptor.drivers"},
		"an empty list":            {native.NewListDriver(native.Ordered), "bigip.go.argument"},
		"a list with nil":          {native.NewListDriver(native.Ordered, nil), "bigip.go.argument"},
		"a cache of nothing":       {cached(nil), "bigip.go.argument"},
		"a negative age":           {native.NewCachedDriver(native.RestDriver{Connection: over}, native.CacheOptions{MaxAge: -1}), "bigip.go.argument"},
	} {
		t.Run(name, func(t *testing.T) {
			_, err := native.Open(context.Background(), native.Drivers{"east-a": {test.driver}}, native.Providers{})
			expectCode(t, err, test.code)
		})
	}
}
