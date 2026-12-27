// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bytes"
	"context"
	"errors"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func TestAListOfDriversReadsAndWritesThroughItsFirstDriver(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	var calls atomic.Int64
	tmsh := native.TmshDriver{Connection: connection(t)(native.Fixture(lab))}
	_, device := open(t, native.Drivers{
		"east-a": {tmsh, rest(t)(native.Exchange(forward(lab, &calls), true))},
	}, native.Providers{})
	poolKey := key(t, device, "ltm/pool", pool)

	// The first driver answers, and gives each field that it reads.
	view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{poolKey}})
	if err != nil {
		t.Fatal(err)
	}
	observed, ok := view.Get(poolKey)
	if !ok || observed.Source() != "tmsh" {
		t.Fatalf("observation %v from %q", ok, observed.Source())
	}
	fields := observed.Fields()
	if len(fields) == 0 || observed.SourceOf(fields[0].Name) != "tmsh" {
		t.Fatalf("%d fields, the first from %q", len(fields), observed.SourceOf(fields[0].Name))
	}
	if sources := observed.Sources(); len(sources) != 0 {
		t.Fatalf("sources %v", sources)
	}
	for _, difference := range view.Differences() {
		if difference.Source != "tmsh" || len(difference.Others) == 0 {
			t.Fatalf("difference %+v", difference)
		}
		// The object or the part of the key gives the same difference.
		holder := observed
		for _, part := range observed.Parts() {
			if part.Observation.Key() == difference.Key {
				holder = part.Observation
			}
		}
		if others := holder.Differences()[difference.Field]; len(others) != len(difference.Others) {
			t.Fatalf("difference %+v, the observation gives %+v", difference, others)
		}
	}

	// tmsh carries the whole change, so it is one switch and has no groups.
	tx := transaction(t, device, "ordered-1")
	setRatio(t, tx, poolKey, web1, 5)
	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	preview, err := tx.Preview()
	if err != nil {
		t.Fatal(err)
	}
	if groups := preview.Groups(); len(groups) != 0 {
		t.Fatalf("groups %+v", groups)
	}
	if err := tx.AcceptOrdered(); err != nil {
		t.Fatal(err)
	}
	outcome, err := tx.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() || ratio(t, lab, web1) != 5 {
		t.Fatalf("outcome committed %v, ratio %d", outcome.Committed(), ratio(t, lab, web1))
	}
	outcome.AcceptOrdered()
}

func TestComposedCacheOnlyAnswersExplicitKeptLoads(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	var calls atomic.Int64
	restConnection := connection(t)(native.Exchange(forward(lab, &calls), true))
	children := []native.Driver{native.RestDriver{Connection: restConnection}}
	ordered := native.NewListDriver(native.Ordered, children...)
	children[0] = nil
	cache := native.NewCachedDriver(ordered, native.CacheOptions{MaxAge: 5 * time.Minute, MaxBytes: 1 << 20})
	adaptor, err := native.OpenDrivers(ctx, map[string]native.Driver{"east-a": cache}, native.Providers{})
	if err != nil {
		t.Fatal(err)
	}
	defer adaptor.Close()
	if err := restConnection.Close(); err != nil {
		t.Fatal(err)
	}
	device, err := adaptor.Device("east-a")
	if err != nil {
		t.Fatal(err)
	}
	defer device.Close()
	poolKey := key(t, device, "ltm/pool", pool)
	load := native.LoadOptions{Keys: []native.Key{poolKey}}
	readRatio := func(view *native.View, err error) int64 {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		defer view.Close()
		member, ok := view.Get(poolKey.Part("ltm/pool/members", web1))
		if !ok {
			t.Fatal("pool member missing from view")
		}
		field, ok := member.Field("ratio")
		if !ok {
			t.Fatal("pool member ratio missing from view")
		}
		value, ok := field.Value.Integer()
		if !ok {
			t.Fatal("pool member ratio is not an integer")
		}
		return value
	}
	if value := readRatio(device.LoadKept(ctx, load, time.Minute)); value != 2 {
		t.Fatalf("initial ratio %d", value)
	}
	initial := calls.Load()
	if value := readRatio(device.LoadKept(ctx, load, time.Minute)); value != 2 {
		t.Fatalf("kept ratio %d", value)
	}
	if count := calls.Load(); initial == 0 || count != initial {
		t.Fatalf("kept read used the exchange: calls %d, initial %d", count, initial)
	}

	if value := readRatio(device.Load(ctx, load)); value != 2 {
		t.Fatalf("fresh ratio %d", value)
	}
	fresh := calls.Load()
	if fresh <= initial {
		t.Fatal("default load used the cache")
	}
	if value := readRatio(device.LoadKept(ctx, load, 0)); value != 2 {
		t.Fatalf("zero age ratio %d", value)
	}
	if calls.Load() <= fresh {
		t.Fatal("zero age did not request fresh evidence")
	}
	_, err = device.LoadKept(ctx, load, -time.Nanosecond)
	expectCode(t, err, "bigip.go.argument")

	tx := transaction(t, device, "cached-write-1")
	setRatio(t, tx, poolKey, web1, 5)
	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	outcome, err := tx.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() {
		t.Fatal("the fixture write did not commit")
	}
	if value := readRatio(device.LoadKept(ctx, load, time.Minute)); value != 5 {
		t.Fatalf("the cache kept an old ratio %d", value)
	}
}

func TestComposedDriverRefusesMissingChildren(t *testing.T) {
	ctx := context.Background()
	for _, driver := range []native.Driver{
		native.NewListDriver(native.Ordered),
		native.NewListDriver(native.Ordered, nil),
		native.NewCachedDriver(nil, native.CacheOptions{}),
	} {
		adaptor, err := native.OpenDrivers(ctx, map[string]native.Driver{"east-a": driver}, native.Providers{})
		if adaptor != nil {
			adaptor.Close()
			t.Fatal("opened an adaptor without a usable driver")
		}
		expectCode(t, err, "bigip.go.argument")
	}
}

func TestAListOfDriversTakesOnlyRESTAndTmsh(t *testing.T) {
	lab := fixture(t)
	archive := native.ArchiveDriver{Connection: connection(t)(native.Bytes("a.scf", nil))}
	_, err := native.Open(context.Background(), native.Drivers{
		"east-a": {rest(t)(native.Fixture(lab)), archive},
	}, native.Providers{})
	expectCode(t, err, "bigip.adaptor.drivers")

	_, err = native.Open(context.Background(), native.Drivers{"east-a": {}}, native.Providers{})
	expectCode(t, err, "bigip.go.argument")
}

func TestAConnectionChecksItsAuthorityAndItsCarrier(t *testing.T) {
	for _, authority := range []string{"", "https://bigip.example", "bigip example"} {
		_, err := native.HTTPS(authority, "deploy", native.TLSOptions{})
		expectCode(t, err, "bigip.connection.authority")
	}
	none := []byte("no certificate")
	for _, options := range []native.TLSOptions{
		{CAPEM: none}, {CAPEM: []byte{}}, {CAFile: "missing.pem"}, {CAFile: "missing.pem", CAPEM: none},
		{CAPEM: none, InsecureSkipVerify: true},
	} {
		_, err := native.HTTPS("bigip.example", "deploy", options)
		expectCode(t, err, "bigip.connection.ca")
	}
	file := connection(t)(native.File("lab.ucs"))
	_, err := native.ShellOverREST(file)
	expectCode(t, err, "bigip.connection.carrier")
	_, err = native.ASMShell(file)
	expectCode(t, err, "bigip.connection.carrier")

	https := connection(t)(native.HTTPS("bigip.example:443", "deploy", native.TLSOptions{}))
	shell := connection(t)(native.ShellOverREST(https))
	asm := connection(t)(native.ASMShell(shell))
	tenant := connection(t)(https.WithAccount("tenant-op"))
	drivers := native.Drivers{
		"east-a": {native.TmshDriver{Connection: shell, ASM: asm, Shell: shell, Tmui: &native.TmuiDriver{Connection: tenant}}},
	}
	adaptor, err := native.Open(context.Background(), drivers, native.Providers{})
	if err != nil {
		t.Fatal(err)
	}
	_ = adaptor.Close()

	// A driver of an adaptor keeps its connection, but a closed connection
	// makes no new driver.
	_ = https.Close()
	_, err = native.Open(context.Background(), native.Drivers{"east-a": {native.RestDriver{Connection: https}}}, native.Providers{})
	expectCode(t, err, "bigip.go.closed")
}

func TestEachLoginAsksTheCredentialsFunction(t *testing.T) {
	ctx := context.Background()
	load := func(providers native.Providers) error {
		// No device listens on port 1, so no login sends a password. A
		// connection keeps the first credentials function that it gets, so each
		// load has a new one.
		https := connection(t)(native.HTTPS("127.0.0.1:1", "deploy", native.TLSOptions{}))
		adaptor, device := open(t, native.Drivers{"east-a": {native.RestDriver{Connection: https}}}, providers)
		defer adaptor.Close()
		_, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{key(t, device, "ltm/pool", pool)}})
		return err
	}

	expectCode(t, load(native.Providers{}), "bigip.credentials.none")

	var asked atomic.Int64
	refused := native.CredentialsFunc(func(_ context.Context, authority, account string) ([]byte, error) {
		asked.Add(1)
		if authority != "127.0.0.1:1" || account != "deploy" {
			t.Errorf("asked for %s on %s", account, authority)
		}
		return nil, errors.New("no password")
	})
	problem := expectCode(t, load(native.Providers{Credentials: refused}), "bigip.credentials.failed")
	if problem.Class != bigip.ClassUnauthenticated || asked.Load() == 0 {
		t.Fatalf("class %s, asked %d times", problem.Class, asked.Load())
	}

	// The library overwrites each password that the function gave.
	var lock sync.Mutex
	var given [][]byte
	password := native.CredentialsFunc(func(context.Context, string, string) ([]byte, error) {
		lock.Lock()
		defer lock.Unlock()
		given = append(given, []byte("dummy-password"))
		return given[len(given)-1], nil
	})
	if err := load(native.Providers{Credentials: password}); err == nil {
		t.Fatal("a load from a closed port succeeded")
	}
	lock.Lock()
	defer lock.Unlock()
	if len(given) == 0 {
		t.Fatal("the login did not ask for the password")
	}
	for _, value := range given {
		if !bytes.Equal(value, make([]byte, len(value))) {
			t.Fatalf("a password stays in memory: %q", value)
		}
	}
}
