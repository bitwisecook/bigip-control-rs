// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func TestWorkloadStatusKeepsTheWordsOfTheDevice(t *testing.T) {
	exchange := transport.ExchangeFunc(func(_ context.Context, request *transport.Request) (*transport.Response, error) {
		if request.Method != "GET" {
			t.Errorf("unexpected %s %s", request.Method, request.Target)
		}
		var body string
		switch request.Target {
		case "/mgmt/tm/ltm/pool/~P~web?expandSubcollections=true":
			body = `{"fullPath":"/P/web","generation":9}`
		case "/mgmt/tm/ltm/pool/stats":
			body = `{"entries":{"web":{"nestedStats":{"entries":{
			    "tmName":{"description":"/P/web"},
			    "status.availabilityState":{"description":"offline"},
			    "status.enabledState":{"description":"enabled"},
			    "status.statusReason":{"description":"The members are down"}}}}}}`
		case "/mgmt/tm/sys/folder/~P":
			body = `{"fullPath":"/P"}`
		default:
			return &transport.Response{Status: 404, Body: []byte(`{"code":404}`)}, nil
		}
		return &transport.Response{Status: 200, Body: []byte(body)}, nil
	})
	_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(exchange, true))}}, native.Providers{})
	document := []byte(`
version: 1
application: checkout
owner: payments
components:
  a: {kind: ltm/pool, role: edge, name: /P/web, spec: {load-balancing-mode: ratio-member}}
  b: {kind: ltm/pool, role: edge, name: /P/new, spec: {load-balancing-mode: ratio-member}}
`)
	report, err := device.WorkloadStatus(context.Background(), document, map[string]string{"edge": "east-a"})
	if err != nil {
		t.Fatal(err)
	}
	if len(report) != 2 {
		t.Fatalf("unexpected report: %+v", report)
	}
	web, made := report[0], report[1]
	if *web.Object.Name != "/P/web" || web.State != native.StateOffline || web.NoStatus != nil ||
		*web.Enabled != "enabled" || *web.Reason != "The members are down" {
		t.Fatalf("unexpected status: %+v", web)
	}
	if made.State != native.StateAbsent || made.Availability != nil {
		t.Fatalf("unexpected status: %+v", made)
	}
	_, err = device.WorkloadStatus(context.Background(), document, map[string]string{"edge": "other"})
	expectCode(t, err, "bigip.preview.path")
}
