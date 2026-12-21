// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package adaptor_test

import (
	"context"
	"encoding/json"
	"errors"
	"net/netip"
	"net/url"
	"os"
	"path/filepath"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func TestManagedGraph(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to replay fixtures")
	}
	source := filepath.Join(t.TempDir(), "tenant.scf")
	const scf = `
ltm monitor tcp /Tenant/App/check { interval 5
    timeout 16
}
ltm pool /Tenant/App/backend {
    monitor /Tenant/App/check
    members {
        /Tenant/App/named:8443 { address 2001:db8::21%7 }
        /Tenant/App/unknown:8443 { }
    }
}
ltm virtual /Tenant/App/listener {
    destination /Tenant/App/[2001:db8::10%0]:443
    pool /Tenant/App/backend
}
ltm virtual /Tenant/App/without-pool {
    destination /Tenant/App/192.0.2.42:443
}
`
	if err := os.WriteFile(source, []byte(scf), 0600); err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	client := bigip.Client{Executable: bridge}
	site := adaptor.New(client, "east", transport.Archive(source, transport.SCF))
	virtual, err := site.VirtualServer("/Tenant/App/listener")
	if err != nil {
		t.Fatal(err)
	}
	if virtual.Path().Partition() != "Tenant" || virtual.Path().Folder().Parent() != "/Tenant" {
		t.Fatalf("wrong path model: %s", virtual.Path())
	}
	if _, err := adaptor.New(client, "west", transport.Archive(source, transport.SCF)).Resolve(virtual.ID()); err == nil {
		t.Fatal("foreign identity accepted")
	}
	destination, err := virtual.Destination(ctx)
	if err != nil {
		t.Fatal(err)
	}
	domain, scoped := destination.RouteDomain()
	if domain != 0 || !scoped || destination.IP() != netip.MustParseAddr("2001:db8::10") {
		t.Fatalf("lost explicit route domain: %+v", destination)
	}
	pool, err := virtual.Pool(ctx)
	if err != nil || pool == nil {
		t.Fatalf("pool %v: %v", pool, err)
	}
	members, err := pool.Members(ctx)
	if err != nil || len(members) != 2 || members[0].Endpoint == nil || members[1].Endpoint != nil {
		t.Fatalf("members %v: %v", members, err)
	}
	port, ok := members[0].Endpoint.Port()
	scope, explicit := members[0].Endpoint.RouteDomain()
	if members[0].Name != "/Tenant/App/named:8443" || port != 8443 || !ok || scope != 7 || !explicit {
		t.Fatalf("wrong endpoint: %+v", members[0])
	}
	monitors, err := pool.Monitors(ctx)
	if err != nil || len(monitors) != 1 || monitors[0].Path() != "/Tenant/App/check" {
		t.Fatalf("monitors %v: %v", monitors, err)
	}
	noPool, err := site.VirtualServer("/Tenant/App/without-pool")
	if err != nil {
		t.Fatal(err)
	}
	if pool, err := noPool.Pool(ctx); err != nil || pool != nil {
		t.Fatalf("expected confirmed unset pool, got %v: %v", pool, err)
	}
	missing, _ := site.VirtualServer("/Tenant/App/missing")
	var unavailable *adaptor.ProjectionError
	if _, err := missing.Destination(ctx); !errors.As(err, &unavailable) {
		t.Fatalf("expected typed projection error, got %v", err)
	}
	configured, err := estate.NewDesiredObject(virtual.ID(), estate.ListenerConfiguration{Destination: destination, Pool: pool.Path()}, pool.ID())
	if err != nil {
		t.Fatal(err)
	}
	var desired struct{ Destination, Pool string }
	if err := json.Unmarshal(configured.Desired, &desired); err != nil || desired.Destination != "/Tenant/App/[2001:db8::10%0]:443" ||
		desired.Pool != "/Tenant/App/backend" {
		t.Fatalf("configuration %+v: %v", desired, err)
	}
	if _, err := estate.NewDesiredObject(virtual.ID(), estate.PoolConfiguration{}); err == nil {
		t.Fatal("mismatched configuration accepted")
	}
}

func TestTypedRouteRejectsArchiveAndRepeatedQuery(t *testing.T) {
	client := bigip.Client{}
	if _, err := rest.NewRoute(client, transport.Archive("fixture", transport.SCF), "/mgmt/tm/ltm/virtual"); err == nil {
		t.Fatal("expected a carrier error")
	}
	route, err := rest.NewRoute(client, transport.REST("example.invalid", "reader", "fixture"), "/mgmt/tm/ltm/virtual")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := route.Get(context.Background(), url.Values{"$top": {"1", "2"}}); err == nil {
		t.Fatal("expected duplicate query arguments to fail before inspection")
	}
}
