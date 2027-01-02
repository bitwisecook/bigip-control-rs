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
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

func TestAListHasTypedItems(t *testing.T) {
	ctx := context.Background()
	file := must[*native.Connection](t)(native.File("../../../fixtures/lists.scf"))
	defer file.Close()
	drivers := native.Drivers{"backup": {native.ArchiveDriver{Connection: file}}}
	adaptor := must[*native.Adaptor](t)(native.Open(ctx, drivers, native.Providers{}))
	defer adaptor.Close()
	device := must[*native.Device](t)(adaptor.Device("backup"))
	defer device.Close()
	view := must[*native.View](t)(device.Load(ctx, native.LoadOptions{Kinds: []string{
		objects.KindLTMProfileHTTP, objects.KindLTMProfileHttp2,
		objects.KindLTMMessageRoutingDiameterProfileSession, objects.KindSysSshd,
		objects.KindLTMMonitorTCP, objects.KindLTMMonitorICMP, objects.KindLTMMonitorHTTPS,
	}}))

	for name, want := range map[string][]string{
		"/Common/two-words": {"session", "basket"}, "/Common/one-word": {"session"}, "/Common/no-word": {},
	} {
		profile := must[objects.LTMProfileHTTP](t)(objects.Get[objects.LTMProfileHTTP](view, name))
		if got := must[[]string](t)(profile.EncryptCookies()); got == nil || !slices.Equal(got, want) {
			t.Errorf("%s has the cookies %q", name, got)
		}
	}
	modes := must[[]objects.LTMProfileHttp2ActivationModes](t)(
		must[objects.LTMProfileHttp2](t)(objects.Get[objects.LTMProfileHttp2](view, "/Common/modes")).ActivationModes())
	if !slices.Equal(modes, []objects.LTMProfileHttp2ActivationModes{objects.LTMProfileHttp2ActivationModesAlpn, "h3"}) ||
		!modes[0].Known() || modes[1].Known() {
		t.Errorf("the modes are %q", modes)
	}
	peer := must[objects.LTMMessageRoutingDiameterProfileSession](t)(
		objects.Get[objects.LTMMessageRoutingDiameterProfileSession](view, "/Common/peer"))
	if ids := must[[]objects.Number](t)(peer.ArrayAcctApplicationID()); !slices.Equal(ids, []objects.Number{objects.Int(3), objects.Int(4)}) {
		t.Errorf("the applications are %v", ids)
	}
	allow := must[[]objects.ValueOrText[model.Network]](t)(
		must[objects.SysSshd](t)(objects.Get[objects.SysSshd](view, "")).Allow())
	if len(allow) != 3 {
		t.Fatalf("sshd permits %v", allow)
	}
	if network, ok := allow[1].Value(); !ok || network.Bits != 32 || network.String() != "192.0.2.5" {
		t.Errorf("the second item is %v", allow[1])
	}
	for _, text := range []string{"10.0.0.1", "10.0.0.1/32", "10.1.2.3%5/8", "::1%2", "any", "any6%2", "::/0"} {
		if network := must[model.Network](t)(model.ParseNetwork(text)); network.String() != text {
			t.Errorf("%s became %s", text, network)
		}
	}
	if text, ok := allow[2].Text(); !ok || text != "ALL" {
		t.Errorf("the third item is %v", allow[2])
	}

	own := must[model.ProbeTarget](t)(
		must[objects.LTMMonitorTCP](t)(objects.Get[objects.LTMMonitorTCP](view, "/Common/own-port")).Destination())
	if own != (model.ProbeTarget{Port: 8080, HasPort: true}) {
		t.Errorf("the first monitor probes %v", own)
	}
	six := must[model.ProbeTarget](t)(
		must[objects.LTMMonitorHTTPS](t)(objects.Get[objects.LTMMonitorHTTPS](view, "/Common/six")).Destination())
	if six.Port != 443 || six.String() != "2001:db8::5.443" {
		t.Errorf("the second monitor probes %v", six)
	}
	one := must[model.ProbeTarget](t)(
		must[objects.LTMMonitorICMP](t)(objects.Get[objects.LTMMonitorICMP](view, "/Common/one-host")).Destination())
	if one != (model.ProbeTarget{Address: must[model.Address](t)(model.ParseAddress("192.0.2.5")), Bare: true}) {
		t.Errorf("the third monitor probes %v", one)
	}
	for _, text := range []string{"*:*", "*:80", "*", "192.0.2.5%2:*", "2001:db8::5.*", "2001:db8::5"} {
		if target := must[model.ProbeTarget](t)(model.ParseProbeTarget(text)); target.String() != text {
			t.Errorf("%s became %s", text, target)
		}
	}
	for _, text := range []string{"", "web", "*:http", "192.0.2.5:70000"} {
		if _, err := model.ParseProbeTarget(text); err == nil {
			t.Errorf("%q is the destination of a monitor", text)
		}
	}

	tx := must[*native.Transaction](t)(device.Transaction("lists-1"))
	defer tx.Close()
	objects.EditLTMProfileHttp2(tx, objects.At[objects.LTMProfileHttp2]("/Common/modes")).
		SetActivationModes(objects.LTMProfileHttp2ActivationModesNpn, "h3")
	if err := tx.Err(); err != nil {
		t.Errorf("an open set refuses a new word: %v", err)
	}
	objects.EditLTMPool(tx, objects.At[objects.LTMPool]("/Common/web")).SetServiceDownAction("explode")
	if !errors.Is(tx.Err(), bigip.ErrInvalid) {
		t.Errorf("a closed set takes a new word: %v", tx.Err())
	}
}
