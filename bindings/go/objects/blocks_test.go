// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package objects_test

import (
	"context"
	"errors"
	"slices"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

func blocks(t *testing.T) *native.View {
	ctx := context.Background()
	file := must[*native.Connection](t)(native.File("../../../fixtures/blocks.scf"))
	defer file.Close()
	drivers := native.Drivers{"backup": {native.ArchiveDriver{Connection: file}}}
	adaptor := must[*native.Adaptor](t)(native.Open(ctx, drivers, native.Providers{}))
	defer adaptor.Close()
	device := must[*native.Device](t)(adaptor.Device("backup"))
	defer device.Close()
	return must[*native.View](t)(device.Load(ctx, native.LoadOptions{Kinds: []string{
		objects.KindLTMProfileHTTP, objects.KindNetDNSResolver,
		objects.KindNetTunnelsTunnel, objects.KindAPMPolicyPolicyItem,
	}}))
}

func TestOneBlockHasTypedFieldsAndLinks(t *testing.T) {
	view := blocks(t)
	plain := must[objects.LTMProfileHTTP](t)(objects.Get[objects.LTMProfileHTTP](view, "/Common/plain"))
	// The file leaves out the block, so each of its fields is unknown.
	var problem *bigip.Error
	_, err := must[objects.LTMProfileHTTPExplicitProxy](t)(plain.ExplicitProxy()).Enabled()
	if !errors.As(err, &problem) || problem.Code != "bigip.view.not-provided" {
		t.Errorf("a block that the file leaves out gives %v", err)
	}
	profile := must[objects.LTMProfileHTTP](t)(objects.Get[objects.LTMProfileHTTP](view, "/Common/proxy"))
	proxy := must[objects.LTMProfileHTTPExplicitProxy](t)(profile.ExplicitProxy())
	if !must[bool](t)(proxy.Enabled()) {
		t.Error("the proxy is not enabled")
	}
	users := must[objects.Users](t)(must[objects.NetTunnelsTunnel](t)(proxy.TunnelName()).UsedBy())
	if len(users.Users) != 1 || users.Users[0].Field != "explicit-proxy.tunnel-name" || users.Users[0].Owner() != objects.Object(profile) {
		t.Errorf("the tunnel has the users %v", users.Users)
	}
}

func TestBlocksWithNamesAreFoundAtEachDepth(t *testing.T) {
	resolver := must[objects.NetDNSResolver](t)(objects.Get[objects.NetDNSResolver](blocks(t), "/Common/names"))
	var zones, servers []string
	for name, zone := range must[objects.Parts[objects.NetDNSResolverForwardZone]](t)(resolver.ForwardZones()).All() {
		zones = append(zones, name)
		for name := range must[objects.Parts[objects.NetDNSResolverForwardZoneNameserver]](t)(zone.Nameservers()).All() {
			servers = append(servers, name)
		}
	}
	if !slices.Equal(zones, []string{"example.com", "example.net"}) ||
		!slices.Equal(servers, []string{"192.0.2.53:53", "192.0.2.54:53", "198.51.100.53:53"}) {
		t.Errorf("got the zones %q and the servers %q", zones, servers)
	}
}

func TestBlocksWithoutNamesKeepTheirOrder(t *testing.T) {
	start := must[objects.APMPolicyPolicyItem](t)(objects.Get[objects.APMPolicyPolicyItem](blocks(t), "/Common/start"))
	var next []string
	for _, rule := range must[[]objects.APMPolicyPolicyItemRule](t)(start.Rules()) {
		next = append(next, must[objects.APMPolicyPolicyItem](t)(rule.NextItem()).Name())
	}
	if !slices.Equal(next, []string{"/Common/allow", "/Common/deny"}) {
		t.Errorf("the next items are %q", next)
	}
}
