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

func loadPool(t *testing.T, device *native.Device, maxAge *time.Duration) *native.View {
	t.Helper()
	view, err := device.Load(context.Background(), native.LoadOptions{
		Keys: []native.Key{key(t, device, "ltm/pool", pool)}, MaxAge: maxAge,
	})
	if err != nil {
		t.Fatal(err)
	}
	return view
}

func wantRatio(t *testing.T, device *native.Device, maxAge *time.Duration, want string) {
	t.Helper()
	observed, _ := loadPool(t, device, maxAge).Get(key(t, device, "ltm/pool", pool))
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
		native.CachedDriver{Driver: rest(t)(native.Exchange(forward(lab, &calls), true)), MaxAge: time.Hour},
	}}, native.Providers{})
	start := time.Now()
	loadPool(t, device, nil)
	answered, requests := time.Now(), calls.Load()
	changeElsewhere(t, lab, 5)

	view := loadPool(t, device, nil)
	wantRatio(t, device, nil, "2")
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
	wantRatio(t, device, new(time.Duration(0)), "5")
	wantRatio(t, device, nil, "5")
	changeElsewhere(t, lab, 6)
	wantRatio(t, device, new(time.Hour), "5")
	if err := device.ClearCaches(); err != nil {
		t.Fatal(err)
	}
	if found := caches(t, device); found[0].Entries != 0 {
		t.Fatalf("caches %+v", found)
	}
	wantRatio(t, device, nil, "6")
	_, err := device.Load(context.Background(), native.LoadOptions{Kinds: []string{"ltm/pool"}, MaxAge: new(-time.Second)})
	expectCode(t, err, "bigip.go.argument")
}

func TestNamesComeFromTheCache(t *testing.T) {
	lab := fixture(t)
	var calls atomic.Int64
	_, device := open(t, native.Drivers{"east-a": {
		native.CachedDriver{Driver: rest(t)(native.Exchange(forward(lab, &calls), true)), MaxAge: time.Hour},
	}}, native.Providers{})
	for range 2 {
		names, err := device.Names(context.Background(), "ltm/pool")
		if err != nil || len(names) != 1 || names[0] != key(t, device, "ltm/pool", pool) {
			t.Fatalf("names %v: %v", names, err)
		}
	}
	requests := calls.Load()
	if _, err := device.Names(context.Background(), "ltm/pool"); err != nil || calls.Load() != requests {
		t.Fatalf("%d requests after %d: %v", calls.Load(), requests, err)
	}
}

func TestAWriteNeverUsesAKeptAnswer(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	_, device := open(t, native.Drivers{"east-a": {
		native.CachedDriver{Driver: rest(t)(native.Fixture(lab)), MaxAge: time.Hour},
	}}, native.Providers{})
	kept := loadPool(t, device, nil)
	changeElsewhere(t, lab, 5)
	wantRatio(t, device, nil, "2")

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
	wantRatio(t, device, nil, "7")

	// A revert finds a later change by another program, although the cache does not have it.
	changeElsewhere(t, lab, 9)
	wantRatio(t, device, nil, "7")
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
		native.CachedDriver{Driver: rest(t)(native.Exchange(exchange, true)), MaxAge: time.Hour},
	}}, native.Providers{})
	wantRatio(t, device, nil, "2")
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
	wantRatio(t, device, nil, "4")
}

func TestCachesAndListsNest(t *testing.T) {
	lab := fixture(t)
	first := rest(t)(native.Fixture(lab))
	second := native.TmshDriver{Connection: connection(t)(native.Fixture(lab))}
	cached := func(driver native.Driver) native.Driver {
		return native.CachedDriver{Driver: driver, MaxAge: time.Hour, MaxBytes: 1 << 20}
	}
	for name, test := range map[string]struct {
		drivers []native.Driver
		caches  int
	}{
		"cache of a list":                 {[]native.Driver{cached(native.DriverList{first, second})}, 1},
		"list of a cache":                 {[]native.Driver{native.DriverList{cached(first), second}}, 1},
		"cache of a list of caches":       {[]native.Driver{cached(native.DriverList{cached(first), cached(second)})}, 3},
		"drivers of an authority, cached": {[]native.Driver{cached(first), second}, 1},
	} {
		t.Run(name, func(t *testing.T) {
			_, device := open(t, native.Drivers{"east-a": test.drivers}, native.Providers{})
			if found := caches(t, device); len(found) != test.caches {
				t.Fatalf("caches %+v", found)
			}
			loadPool(t, device, nil)
			commitRatio(t, device, 11)
			wantRatio(t, device, nil, "11")
			commitRatio(t, device, 12)
			wantRatio(t, device, nil, "12")
		})
	}
}

func TestANameBelongsToARealDriver(t *testing.T) {
	lab := fixture(t)
	over := connection(t)(native.Fixture(lab))
	_, device := open(t, native.Drivers{"east-a": {
		native.CachedDriver{Driver: native.RestDriver{Connection: over, Name: "main"}, MaxAge: time.Hour},
	}}, native.Providers{})
	observed, _ := loadPool(t, device, nil).Get(key(t, device, "ltm/pool", pool))
	if observed.Source() != "main" {
		t.Fatalf("source %q", observed.Source())
	}
	for name, test := range map[string]struct {
		driver native.Driver
		code   string
	}{
		"one name for two drivers": {native.DriverList{native.RestDriver{Connection: over}, native.RestDriver{Connection: over}}, "bigip.adaptor.drivers"},
		"an empty list":            {native.DriverList{}, "bigip.go.argument"},
		"a list with nil":          {native.DriverList{nil}, "bigip.go.argument"},
		"a cache of nothing":       {native.CachedDriver{MaxAge: time.Hour}, "bigip.go.argument"},
		"a negative age":           {native.CachedDriver{Driver: native.RestDriver{Connection: over}, MaxAge: -1}, "bigip.go.argument"},
	} {
		t.Run(name, func(t *testing.T) {
			_, err := native.Open(context.Background(), native.Drivers{"east-a": {test.driver}}, native.Providers{})
			expectCode(t, err, test.code)
		})
	}
}
