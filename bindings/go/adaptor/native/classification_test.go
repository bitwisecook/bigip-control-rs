// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"fmt"
	"strings"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func TestLogProfileClassificationOwnsMarkerEvidence(t *testing.T) {
	const kind = "security/log/profile"
	wire := transport.ExchangeFunc(func(_ context.Context, request *transport.Request) (*transport.Response, error) {
		path, _, _ := strings.Cut(request.Target, "?")
		if request.Method != "GET" || path != "/mgmt/tm/security/log/profile" || len(request.Body) != 0 {
			return nil, fmt.Errorf("unexpected classification fixture request: %s %s", request.Method, path)
		}
		return &transport.Response{Status: 200, Body: []byte(`{"items":[
			{"name":"user","partition":"Common","fullPath":"/Common/user","builtIn":"disabled","generation":14},
			{"name":"unread","partition":"Common","fullPath":"/Common/unread"}
		]}`)}, nil
	})
	_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(wire, false))}}, native.Providers{})
	view, err := device.Load(context.Background(), native.LoadOptions{Kinds: []string{kind}, Whole: true})
	if err != nil {
		t.Fatal(err)
	}
	user, ok := view.Get(key(t, device, kind, "/Common/user"))
	if !ok {
		t.Fatal("no user profile")
	}
	unread, ok := view.Get(key(t, device, kind, "/Common/unread"))
	if !ok {
		t.Fatal("no unread profile")
	}
	if err := view.Close(); err != nil {
		t.Fatal(err)
	}
	if actual := user.Classification(); actual != (native.Classification{
		Kind: native.ClassificationUser, Field: "built-in", Source: "rest", Revision: 14, HasRevision: true,
	}) {
		t.Fatalf("unexpected user classification: %+v", actual)
	}
	if actual := unread.Classification(); actual != (native.Classification{Kind: native.ClassificationUnknown}) {
		t.Fatalf("unexpected unread classification: %+v", actual)
	}
}
