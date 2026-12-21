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

func TestStatisticsKeepExactCountsAndDiagnostics(t *testing.T) {
	ctx := context.Background()
	exchange := transport.ExchangeFunc(func(_ context.Context, request *transport.Request) (*transport.Response, error) {
		var body string
		switch request.Target {
		case "/mgmt/tm/ltm/virtual/~P~service?expandSubcollections=true":
			body = `{"fullPath":"/P/service","generation":9,"description":"configuration"}`
		case "/mgmt/tm/ltm/virtual/stats":
			body = `{"entries":{"present":{"nestedStats":{"entries":{
			    "tmName":{"description":"/P/service"},
			    "clientside.pktsIn":{"value":9007199254740993},
			    "clientside.pktsOut":{"description":"bad"}
			}}},"absent":{"nestedStats":{"entries":{"tmName":{"description":"/P/unseen"}}}}}}`
		default:
			t.Errorf("unexpected request %s", request.Target)
			return &transport.Response{Status: 404}, nil
		}
		return &transport.Response{Status: 200, Body: []byte(body)}, nil
	})
	const kind = "ltm/virtual"
	_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(exchange, true))}}, native.Providers{})
	view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{key(t, device, kind, "/P/service")}})
	if err != nil {
		t.Fatal(err)
	}
	stats, err := device.Statistics(ctx, view, kind)
	if err != nil {
		t.Fatal(err)
	}
	view.Close()
	if stats.View != view || stats.Authority != "east-a" || len(stats.Samples) != 1 || len(stats.Unjoined) != 1 || len(stats.Refused) != 1 {
		t.Fatalf("unexpected facet: %+v", stats)
	}
	sample := stats.Samples[0]
	count, ok := sample.Values[kind+"#clientside.pkts-in"].Integer()
	if !ok || count != 9007199254740993 || sample.Source != "rest" || sample.TimeUnixNS != nil || sample.Epoch != nil {
		t.Fatalf("unexpected sample: %+v", sample)
	}
	if sample.Object.Name == nil || *sample.Object.Name != "/P/service" || stats.Unjoined[0].Keys["tmName"] != "/P/unseen" || stats.Refused[0].Text != "bad" {
		t.Fatalf("unexpected evidence: %+v", stats)
	}
}
