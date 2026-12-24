// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package model_test

import (
	"context"
	"os"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func TestObjectIdentityPathRespectsAuthorityName(t *testing.T) {
	id := model.ObjectID{Authority: "dns", Kind: "gtm/wideip/a", Name: "checkout.example.test"}
	if id.Path() != "" || id.Partition() != "" {
		t.Fatal("an unqualified DNS name is not an object path")
	}
	id.Name = "/Tenant/App/checkout.example.test"
	if path := id.Path(); path.Folder() != "/Tenant/App" || path.Name() != "checkout.example.test" {
		t.Fatalf("unexpected object path %q", path)
	}
	if id.Partition() != "Tenant" {
		t.Fatalf("unexpected partition %q", id.Partition())
	}
}

func TestTypedOperationsWithBridge(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to replay fixtures")
	}
	client := bigip.Client{Executable: bridge}
	ctx := context.Background()

	policy, err := model.ParseMonitorPolicy(ctx, client, "/Common/tcp")
	if err != nil || policy.Mode != "all_of" || len(policy.Monitors) != 1 {
		t.Fatalf("monitor policy = %+v, %v", policy, err)
	}
	quorum, err := model.ParseMonitorPolicy(ctx, client, "min 1 of { /Common/Checkout/tcp /Common/https }")
	if err != nil || quorum.Mode != "at_least" || quorum.Minimum != 1 || len(quorum.Monitors) != 2 ||
		quorum.Monitors[0] != "/Common/Checkout/tcp" || quorum.Monitors[1] != "/Common/https" {
		t.Fatalf("quorum monitor policy = %+v, %v", quorum, err)
	}

	endpoint, err := model.ParseEndpoint(ctx, client, "/Tenant/App/2001:db8::1%7.443")
	port, hasPort := endpoint.Port()
	domain, hasDomain := endpoint.RouteDomain()
	if err != nil || endpoint.IP().String() != "2001:db8::1" || port != 443 || !hasPort || domain != 7 || !hasDomain ||
		endpoint.Folder() != "/Tenant/App" {
		t.Fatalf("endpoint = %+v, %v", endpoint, err)
	}
	endpoints, err := model.ParseEndpoints(ctx, client, []string{"/Common/192.0.2.1:80", "/Common/web.example:8080"})
	if err != nil || len(endpoints) != 2 || endpoints[1].Hostname() != "web.example" || endpoints[1].PortSpelling() != "8080" {
		t.Fatalf("endpoints = %+v, %v", endpoints, err)
	}
	same, err := model.ParseEndpoints(ctx, client, []string{
		"/Common/10.0.0.1%5:any", "/Common/10.0.0.1%5:0", "[2001:db8:0::1]:443", "2001:db8::1.443"})
	if err != nil || !same[0].Equal(same[1]) || !same[2].Equal(same[3]) || same[0].Equal(same[2]) {
		t.Fatalf("endpoints with another spelling are not equal: %+v, %v", same, err)
	}
	different, err := model.ParseEndpoints(ctx, client, []string{
		"10.0.0.1:443", "10.0.0.1%0:443", "10.0.0.1%5:443", "10.0.0.1:80", "10.0.0.1", "10.0.0.2:443",
		"/Common/10.0.0.1:443", "/Common/App/10.0.0.1:443", "web.example.test:443"})
	keys := map[model.EndpointKey]bool{}
	for _, endpoint := range different {
		keys[endpoint.Key()] = true
	}
	if err != nil || len(keys) != len(different) {
		t.Fatalf("%d of %d different endpoints have their own key, %v", len(keys), len(different), err)
	}
}
