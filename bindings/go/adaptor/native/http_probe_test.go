// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"crypto/sha256"
	"crypto/tls"
	"encoding/pem"
	"errors"
	"net"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"slices"
	"sync/atomic"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func TestHTTPProbeReturnsPinnedHTTP2Evidence(t *testing.T) {
	t.Setenv("PATH", "")
	issuer, key := handshakeAuthority(t, "private HTTP probe root")
	certificate := handshakeLeaf(t, issuer, key)
	roots := pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: issuer.Raw})
	leaf := sha256.Sum256(certificate.Certificate[0])
	root := sha256.Sum256(issuer.Raw)
	rootSet := sha256.Sum256(root[:])
	var requests atomic.Int32
	server := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		requests.Add(1)
		if r.ProtoMajor != 2 || r.Method != "HEAD" || r.URL.RequestURI() != "/health?view=short" {
			t.Errorf("unexpected probe %s %s %s", r.Method, r.URL, r.Proto)
		}
		w.Header().Set("Location", "/unwanted")
		w.Header().Set("Set-Cookie", "fixture=1")
		w.Header().Set("Server-Timing", "backend;dur=2")
		w.WriteHeader(http.StatusFound)
	}))
	server.TLS = &tls.Config{Certificates: []tls.Certificate{certificate}}
	server.EnableHTTP2 = true
	server.StartTLS()
	defer server.Close()
	endpoint := netip.MustParseAddrPort(server.Listener.Addr().String())
	request := native.HTTPProbeRequest{
		Vantage: "fixture", ScopeRevision: "scope-v1", Endpoint: endpoint,
		Authority: "localhost", Resource: "/health?view=short", Protocol: native.HTTPProbe2,
		Trust: native.HTTPProbeTrust{CAPEM: roots, LeafSHA256: &leaf}, Timeout: 3 * time.Second,
	}
	evidence, err := native.ProbeHTTP(request)
	if err != nil {
		t.Fatal(err)
	}
	if evidence.Vantage != request.Vantage || evidence.ScopeRevision != request.ScopeRevision ||
		evidence.Endpoint != endpoint || evidence.Peer != endpoint || !evidence.Local.IsValid() ||
		evidence.Status != 302 || evidence.Method != native.HTTPProbeHead ||
		evidence.RequestedProtocol != native.HTTPProbe2 || evidence.ObservedProtocol != native.HTTPProbe2 ||
		evidence.Authority != request.Authority || evidence.Resource != request.Resource ||
		evidence.StartedAt.Location() != time.UTC || evidence.HeadersElapsed <= 0 ||
		evidence.Verified == nil || evidence.Verified.Name != "localhost" ||
		evidence.Verified.LeafSHA256 != leaf || evidence.Verified.RootsSHA256 == nil ||
		*evidence.Verified.RootsSHA256 != rootSet {
		t.Fatalf("unexpected evidence: %+v", evidence)
	}
	timing := native.HTTPProbeHeader{Name: "server-timing", Value: "backend;dur=2"}
	if !slices.Contains(evidence.Headers, timing) || slices.ContainsFunc(evidence.Headers, func(header native.HTTPProbeHeader) bool {
		return header.Name == "location" || header.Name == "set-cookie"
	}) {
		t.Fatalf("unexpected headers: %+v", evidence.Headers)
	}
	wrong := leaf
	wrong[0] ^= 1
	changed := request
	changed.Trust.LeafSHA256 = &wrong
	if _, err := native.ProbeHTTP(changed); !errors.Is(err, bigip.ErrIntegrity) {
		t.Fatalf("wrong leaf: %v", err)
	}
	changed = request
	changed.Host = "other.test"
	if _, err := native.ProbeHTTP(changed); !errors.Is(err, bigip.ErrInvalid) {
		t.Fatalf("HTTP/2 override: %v", err)
	}
	if requests.Load() != 1 {
		t.Fatalf("expected one HTTP request, got %d", requests.Load())
	}
}

func TestHTTPProbeDoesNotFallbackFromQUICToTCP(t *testing.T) {
	t.Setenv("PATH", "")
	listener, err := net.ListenTCP("tcp", &net.TCPAddr{IP: net.IPv4(127, 0, 0, 1)})
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	endpoint := listener.Addr().(*net.TCPAddr).AddrPort()
	udp, err := net.ListenUDP("udp", net.UDPAddrFromAddrPort(endpoint))
	if err != nil {
		t.Fatal(err)
	}
	defer udp.Close()
	request := native.HTTPProbeRequest{
		Vantage: "fixture", ScopeRevision: "scope-v1", Endpoint: endpoint,
		Authority: "localhost", Protocol: native.HTTPProbe3, Timeout: 180 * time.Millisecond,
	}
	if result, err := native.ProbeHTTP(request); err == nil || result.Status != 0 {
		t.Fatalf("unexpected QUIC observation: %+v, %v", result, err)
	}
	if err := listener.SetDeadline(time.Now().Add(50 * time.Millisecond)); err != nil {
		t.Fatal(err)
	}
	conn, err := listener.AcceptTCP()
	if conn != nil {
		conn.Close()
		t.Fatal("HTTP/3 opened a TCP connection")
	}
	if failure, ok := err.(net.Error); !ok || !failure.Timeout() {
		t.Fatalf("unexpected listener failure: %v", err)
	}
}
