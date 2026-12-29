// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"fmt"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

const certificateKind = "sys/file/ssl-cert"

func certificateInventory(t *testing.T, status int, body string) native.CertificateExpiryInventory {
	t.Helper()
	var reads atomic.Int32
	wire := transport.ExchangeFunc(func(_ context.Context, request *transport.Request) (*transport.Response, error) {
		path, _, _ := strings.Cut(request.Target, "?")
		if request.Method != "GET" || path != "/mgmt/tm/sys/file/ssl-cert" || len(request.Body) != 0 {
			return nil, fmt.Errorf("unexpected certificate fixture exchange: %s %s", request.Method, path)
		}
		reads.Add(1)
		return &transport.Response{Status: status, Body: []byte(body)}, nil
	})
	_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(wire, false))}}, native.Providers{})
	view, err := device.Load(context.Background(), native.LoadOptions{
		Kinds: []string{certificateKind}, Whole: true, Partial: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	defer view.Close()
	before := reads.Load()
	inventory, err := view.CertificateExpiryInventory()
	if err != nil {
		t.Fatal(err)
	}
	if before == 0 || reads.Load() != before {
		t.Fatalf("native expiry projection made I/O (before %d, after %d)", before, reads.Load())
	}
	if err := view.Close(); err != nil {
		t.Fatal(err)
	}
	_, err = view.CertificateExpiryInventory()
	expectCode(t, err, "bigip.go.closed")
	return inventory
}

func TestCertificateExpiryOwnsExactFileEvidence(t *testing.T) {
	inventory := certificateInventory(t, 200, `{"items":[
		{"name":"a.crt","partition":"Common","fullPath":"/Common/a.crt","expirationDate":-1},
		{"name":"b.crt","partition":"Common","fullPath":"/Common/b.crt","expirationDate":2147483648},
		{"name":"c.crt","partition":"Common","fullPath":"/Common/c.crt","expirationDate":"soon"},
		{"name":"d.crt","partition":"Common","fullPath":"/Common/d.crt"}
	]}`)
	if inventory.Authority != "east-a" || !inventory.Complete || inventory.Refusal != nil ||
		inventory.ReadAt == nil || inventory.ReadAt.Seconds <= 0 || inventory.ReadAt.Nanoseconds >= 1e9 {
		t.Fatalf("wrong inventory metadata: %+v", inventory)
	}
	if len(inventory.Files) != 4 {
		t.Fatalf("wrong file count: %+v", inventory.Files)
	}
	for i, seconds := range []int64{-1, 2147483648} {
		file := inventory.Files[i]
		if file.Key.Kind != certificateKind || file.Unavailable != nil || file.ExpiresAt == nil ||
			file.ExpiresAt.Seconds != seconds || file.ExpiresAt.Nanoseconds != 0 {
			t.Fatalf("invalid expiry evidence for file %d: %+v", i, file)
		}
	}
	for i, state := range []native.ExpiryState{native.ExpiryInvalid, native.ExpiryMissing} {
		file := inventory.Files[i+2]
		if file.ExpiresAt != nil || file.Unavailable == nil || file.Unavailable.State != state {
			t.Fatalf("invalid unavailable evidence for file %d: %+v", i+2, file)
		}
	}
	if inventory.Files[0].Key.Name != "/Common/a.crt" || inventory.Files[3].Key.Name != "/Common/d.crt" {
		t.Fatalf("owned keys differ after closing the view: %+v", inventory.Files)
	}
}

func TestCertificateExpiryDistinguishesEmptyAndRefused(t *testing.T) {
	empty := certificateInventory(t, 200, `{"items":[]}`)
	if !empty.Complete || empty.Refusal != nil || len(empty.Files) != 0 {
		t.Fatalf("expected a complete empty inventory: %+v", empty)
	}
	refused := certificateInventory(t, 403, `{"code":403,"message":"Certificate list refused"}`)
	if refused.Complete || refused.Refusal == nil || refused.Refusal.Class != "denied" ||
		refused.Refusal.Code == "" || len(refused.Files) != 0 {
		t.Fatalf("expected a refused inventory: %+v", refused)
	}
}

func TestCertificateExpiryPreservesUnreadSavedMetadata(t *testing.T) {
	file := connection(t)(native.Bytes("saved.scf", []byte("sys file ssl-cert /Common/saved.crt {\n    revision 1\n}\n")))
	_, device := open(t, native.Drivers{"east-a": {native.ArchiveDriver{Connection: file}}}, native.Providers{})
	view, err := device.Load(context.Background(), native.LoadOptions{Kinds: []string{certificateKind}})
	if err != nil {
		t.Fatal(err)
	}
	defer view.Close()
	report, err := view.CertificateExpiryInventory()
	if err != nil {
		t.Fatal(err)
	}
	if len(report.Files) != 1 || report.Files[0].Key.Name != "/Common/saved.crt" {
		t.Fatalf("expected one saved file: %+v", report.Files)
	}
	row := report.Files[0]
	if row.ExpiresAt != nil || row.Unavailable == nil || row.Unavailable.State != native.ExpiryUnread ||
		row.Unavailable.Reason == native.CertificateNoUnreadReason {
		t.Fatalf("expected unread expiry with a reason: %+v", row)
	}
}
