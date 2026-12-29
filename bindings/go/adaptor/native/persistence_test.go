// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/netip"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func TestPersistenceCountOnTheNativeAdaptor(t *testing.T) {
	ipv4 := model.NewAddress(netip.MustParseAddr("192.0.2.10")).In(0)
	ipv6 := model.NewAddress(netip.MustParseAddr("2001:db8::1")).In(12)
	cases := []struct {
		name     string
		query    native.PersistenceQuery
		selector string
		rows     string
		total    uint64
		drift    bool
		code     string
	}{
		{"client-zero", native.ClientPersistence(ipv4), "client-addr 192.0.2.10%0", "", 0, false, ""},
		{"node-ipv6", native.NodePersistence(ipv6), "node-addr 2001:db8::1%12", "opaque fixture row\n", 1, false, ""},
		{"pool-member", native.PoolMemberPersistence("/Tenant/App/web", ipv6, 8443), "pool /Tenant/App/web node-addr 2001:db8::1%12 node-port 8443", "", 0, false, ""},
		{"incomplete", native.ClientPersistence(ipv4), "client-addr 192.0.2.10%0", "", 1, false, "bigip.persistence.reply"},
		{"physical-member-change", native.ClientPersistence(ipv4), "client-addr 192.0.2.10%0", "", 0, true, "bigip.device.identity-changed"},
	}
	for _, row := range cases {
		t.Run(row.name, func(t *testing.T) {
			var reads atomic.Int32
			exchange := transport.ExchangeFunc(func(_ context.Context, req *transport.Request) (*transport.Response, error) {
				if req.Target != "/mgmt/tm/util/bash" || req.Method != "POST" {
					t.Error("unexpected request outside protected shell")
					return nil, errors.New("unexpected fixture request")
				}
				command := string(req.Body)
				var output string
				switch {
				case strings.Contains(command, "show sys version"):
					output = "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n"
				case strings.Contains(command, "list /cm device recursive self-device base-mac"):
					last := 1
					if row.drift && reads.Load() > 0 {
						last = 2
					}
					output = fmt.Sprintf("cm device /Common/a {\n self-device true\n base-mac 02:00:00:00:00:%02d\n}\n", last)
				case strings.Contains(command, "show ltm persistence persist-records "+row.selector):
					reads.Add(1)
					output = fmt.Sprintf("Sys::Persistent Connections\n%sTotal records returned: %d\n", row.rows, row.total)
				default:
					t.Error("unexpected request scope")
					return nil, errors.New("unexpected fixture scope")
				}
				payload, err := json.Marshal(map[string]string{
					"kind": "tm:util:bash:runstate", "commandResult": output + "\n__bigip_shell_status=0\n",
				})
				return &transport.Response{Status: 200, Body: payload}, err
			})
			https := connection(t)(native.Exchange(exchange, true))
			shell := connection(t)(native.ShellOverREST(https))
			_, device := open(t, native.Drivers{"east-a": {native.TmshDriver{Connection: shell}}}, native.Providers{})
			started := time.Now()
			ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
			defer cancel()
			count, err := device.PersistenceCount(ctx, row.query)
			if row.code != "" {
				expectCode(t, err, row.code)
				if count != (native.PersistenceCount{}) {
					t.Fatal("failed lookup returned a sample")
				}
			} else if err != nil || count.Query != row.query || count.Records != row.total ||
				count.Device.Member != "baseMac:02:00:00:00:00:01" || count.Device.Version != "21.1.0.4" ||
				count.Device.Build != "0.0.3" || count.ReadStartedAt.Before(started) ||
				count.ReadStartedAt.After(time.Now()) || count.ReadStartedAt.Location() != time.UTC {
				t.Fatalf("count = %+v, error = %v", count, err)
			}
			if reads.Load() != 1 {
				t.Fatalf("reads = %d, want one", reads.Load())
			}
			_, err = device.PersistenceCount(ctx, native.ClientPersistence(model.NewAddress(netip.MustParseAddr("fe80::1%en0"))))
			if !errors.Is(err, bigip.ErrInvalid) || reads.Load() != 1 {
				t.Fatalf("invalid scope reached the carrier or returned the wrong error: %v", err)
			}
		})
	}
}
