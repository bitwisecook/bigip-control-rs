// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"net"
	"net/netip"
	"os"
	"strings"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func tmshFixture(t *testing.T) *native.Connection {
	t.Helper()
	if os.Getenv("BIGIP_TMSH_TRANSPORT") == "rest" {
		host := os.Getenv("BIGIP_HOST")
		insecure := host == "127.0.0.1" && os.Getenv("BIGIP_REST_TEST_INSECURE") == "1"
		https := connection(t)(native.HTTPS(net.JoinHostPort(host, os.Getenv("BIGIP_REST_PORT")), os.Getenv("BIGIP_USERNAME"),
			native.TLSOptions{InsecureSkipVerify: insecure}))
		return connection(t)(native.ShellOverREST(https))
	}
	port := os.Getenv("BIGIP_SSH_FIXTURE_PORT")
	if port == "" {
		t.Skip("requires a loopback tmsh fixture")
	}
	return connection(t)(native.SSH(net.JoinHostPort("127.0.0.1", port), "reader", os.Getenv("BIGIP_SSH_FIXTURE_KNOWN_HOSTS")))
}

func TestTmshTopologyFixture(t *testing.T) {
	providers := native.Providers{Credentials: func(context.Context, string, string) ([]byte, error) {
		return []byte("fixture"), nil
	}}
	_, device := open(t, native.Drivers{"east-a": {native.TmshDriver{Connection: tmshFixture(t)}}}, providers)
	get := func(name, kind, path string, follow ...string) *native.Observation {
		t.Helper()
		wanted := key(t, device, kind, path)
		view, err := device.Load(context.Background(), native.LoadOptions{Keys: []native.Key{wanted}, Follow: follow})
		if err != nil {
			t.Fatal(err)
		}
		found, ok := view.Get(wanted)
		if !ok || found.Presence() != native.Present {
			t.Fatalf("no %s", name)
		}
		return found
	}
	text := func(found *native.Observation, name string) string {
		t.Helper()
		field, ok := found.Field(name)
		if !ok || field.State != native.Known {
			t.Fatalf("%s: %s is %v", found.Key(), name, field.State)
		}
		return field.Value.String()
	}

	virtual := get("virtual", "ltm/virtual", "/Tenant/App/checkout")
	destination, err := model.ParseDestination(text(virtual, "destination"))
	domain, explicit := destination.RouteDomain()
	if err != nil || destination.Addr() != netip.MustParseAddr("2001:db8::10") || !explicit || domain != 0 || destination.Port() != 443 {
		t.Fatalf("destination %v, %v", destination, err)
	}
	rules, _ := virtual.Field("rules")
	if names := rules.Value.Items(); len(names) != 1 || names[0].String() != "/Tenant/App/policy" {
		t.Fatalf("rules: %v", names)
	}
	if source := text(get("iRule", "ltm/rule", "/Tenant/App/policy"), "code"); !strings.Contains(source, "HTTP_REQUEST") {
		t.Fatalf("iRule source: %q", source)
	}
	backend := get("pool", "ltm/pool", text(virtual, "default-pool"))
	if backend.Key().Name != "/Tenant/App/backend" || len(backend.Parts()) != 1 {
		t.Fatalf("pool %v with %d members", backend.Key(), len(backend.Parts()))
	}
	address, port, hasPort := backend.Parts()[0].PoolMemberEndpoint()
	if address.Addr != netip.MustParseAddr("192.0.2.21") || !hasPort || port != 8443 {
		t.Fatalf("member %v port %d", address, port)
	}
	policy, err := model.ParseMonitorPolicy(context.Background(), bigip.Client{}, text(backend, "monitor"))
	if err != nil || policy.Mode != "all_of" || len(policy.Monitors) != 1 {
		t.Fatalf("monitor policy: %v, %v", policy, err)
	}
	monitor := get("monitor", "ltm/monitor/tcp", policy.Monitors[0])
	if text(monitor, "interval") != "5" || text(monitor, "timeout") != "16" {
		t.Fatalf("monitor %v", monitor.Fields())
	}
}
