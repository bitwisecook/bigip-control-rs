// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package model_test

import (
	"math"
	"net/netip"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func TestMaxRouteDomainRoundTrip(t *testing.T) {
	domain := model.RouteDomain(math.MaxUint32)
	ip := netip.MustParseAddr("2001:db8::1")
	destination := model.NewDestination(ip, 443).In(domain)
	if value, present := destination.RouteDomain(); value != domain || !present {
		t.Fatalf("destination lost route domain %d: %s", domain, destination)
	}
	if parsed, err := model.ParseDestination(destination.String()); parsed != destination || err != nil {
		t.Fatalf("destination round trip returned %s, %v", parsed, err)
	}
	address := destination.Address()
	if value, present := address.RouteDomain(); value != domain || !present {
		t.Fatalf("address lost route domain %d: %s", domain, address)
	}
	if parsed, err := model.ParseAddress(address.String()); parsed != address || err != nil {
		t.Fatalf("address round trip returned %s, %v", parsed, err)
	}
}
