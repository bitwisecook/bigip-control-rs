// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"errors"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func TestALoadGivesATypedView(t *testing.T) {
	lab := fixture(t)
	_, device := openFixture(t, lab)
	poolKey := key(t, device, "ltm/pool", pool)
	if poolKey != (native.Key{Kind: "ltm/pool", Name: pool}) {
		t.Fatalf("key %v", poolKey)
	}

	view, err := device.Load(context.Background(), native.LoadOptions{Keys: []native.Key{poolKey}})
	if err != nil {
		t.Fatal(err)
	}
	if view.Len() != 1 || view.Authority() != "east-a" {
		t.Fatalf("view of %d objects for %q", view.Len(), view.Authority())
	}
	observed, ok := view.Get(poolKey)
	if !ok || observed.Presence() != native.Present || observed.Source() != "rest" {
		t.Fatalf("observation %v %v %q", ok, observed.Presence(), observed.Source())
	}
	mode, ok := observed.Field("load-balancing-mode")
	if text, isText := mode.Value.Text(); !ok || mode.State != native.Known || mode.Value.Kind() != native.TextValue || !isText || text == "" {
		t.Fatalf("load-balancing-mode %+v", mode)
	}
	parts := observed.Parts()
	if len(parts) != 2 {
		t.Fatalf("%d parts", len(parts))
	}
	web1Ratio, ok := parts[0].Observation.Field("ratio")
	if got, isInteger := web1Ratio.Value.Integer(); !ok || !isInteger || got != 2 {
		t.Fatalf("ratio of the first member %+v", web1Ratio)
	}
	members, ok := observed.Field("members")
	items := members.Value.Items()
	if first, _ := items[0].Text(); !ok || members.Value.Kind() != native.ListValue || len(items) != 2 || first != web1 {
		t.Fatalf("members %+v", members)
	}

	_, err = device.Load(context.Background(), native.LoadOptions{})
	if problem := expectCode(t, err, "bigip.c.argument"); problem.Class != bigip.ClassInvalid || !errors.Is(err, bigip.ErrInvalid) {
		t.Fatalf("class %s", problem.Class)
	}
	if _, err := device.Key("ltm/no-such-kind", "/P/x"); err == nil {
		t.Fatal("an unknown kind has a key")
	}
}

func TestPoolMemberEndpointUsesLoadedArchiveFields(t *testing.T) {
	const source = `
ltm pool /Common/backend {
    members {
        /Common/192.0.2.8%0:8443 { }
        /Common/node:any { address 2001:db8::8%7 }
        /Common/unresolved:8443 { }
    }
}
`
	file := connection(t)(native.Bytes("fixture.scf", []byte(source)))
	_, device := open(t, native.Drivers{"east-a": {native.ArchiveDriver{Connection: file}}}, native.Providers{})
	poolKey := key(t, device, "ltm/pool", "/Common/backend")
	view, err := device.Load(context.Background(), native.LoadOptions{Keys: []native.Key{poolKey}})
	if err != nil {
		t.Fatal(err)
	}
	pool, ok := view.Get(poolKey)
	if !ok {
		t.Fatal("pool is unavailable")
	}
	if err := view.Close(); err != nil {
		t.Fatal(err)
	}

	for _, want := range []struct {
		name, address string
		port          uint16
		hasPort       bool
	}{
		{"/Common/192.0.2.8%0:8443", "192.0.2.8%0", 8443, true},
		{"/Common/node:any", "2001:db8::8%7", 0, true},
		{"/Common/unresolved:8443", "", 0, false},
	} {
		member, ok := pool.Part(want.name)
		if !ok {
			t.Fatalf("member %s is unavailable", want.name)
		}
		address, port, hasPort := (native.Part{Name: want.name, Observation: member}).PoolMemberEndpoint()
		if address.String() != want.address || port != want.port || hasPort != want.hasPort {
			t.Errorf("%s: endpoint = (%q, %d, %t), want (%q, %d, %t)",
				want.name, address.String(), port, hasPort, want.address, want.port, want.hasPort)
		}
	}
}
