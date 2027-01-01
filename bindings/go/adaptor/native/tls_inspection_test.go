// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bufio"
	"bytes"
	"context"
	"crypto/tls"
	"encoding/pem"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"runtime"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

func TestInspectTLSHandshakeExactSocket(t *testing.T) {
	t.Setenv("PATH", "")
	issuer, key := handshakeAuthority(t, "inspection trust root")
	leaf := handshakeLeaf(t, issuer, key)
	roots := pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: issuer.Raw})

	type endpoints struct{ client, listener netip.AddrPort }
	seen := make(chan endpoints, 1)
	closed := make(chan netip.AddrPort, 1)
	target := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodHead || r.URL.Path != "/health" {
			t.Errorf("unexpected application request %s %s", r.Method, r.URL.Path)
		}
		listener := r.Context().Value(http.LocalAddrContextKey).(*net.TCPAddr).AddrPort()
		select {
		case seen <- endpoints{netip.MustParseAddrPort(r.RemoteAddr), listener}:
		default:
			t.Error("duplicate application request")
		}
		w.WriteHeader(http.StatusNoContent)
	}))
	target.Config.ConnState = func(conn net.Conn, state http.ConnState) {
		if state == http.StateClosed {
			closed <- conn.RemoteAddr().(*net.TCPAddr).AddrPort()
		}
	}
	target.TLS = &tls.Config{Certificates: []tls.Certificate{leaf}}
	target.StartTLS()
	defer target.Close()

	fixture := &tcpFixture{t: t}
	management := httptest.NewUnstartedServer(fixture)
	management.TLS = &tls.Config{Certificates: []tls.Certificate{leaf}}
	management.StartTLS()
	defer management.Close()
	port := management.Listener.Addr().(*net.TCPAddr).Port
	https := connection(t)(native.HTTPS(fmt.Sprintf("localhost:%d", port), "reader", native.TLSOptions{CAPEM: roots}))
	carrier := connection(t)(native.ShellOverREST(https))
	driver := native.TmshDriver{Connection: carrier}
	providers := native.Providers{Credentials: func(context.Context, string, string) ([]byte, error) {
		return []byte("fixture"), nil
	}}
	identity := profile.DeviceIdentity{Member: tcpFixtureMember, Version: "21.1.0.4", Build: "0.0.3"}

	var live *native.TLSConnection
	endpoint := target.Listener.Addr().(*net.TCPAddr).AddrPort()
	result, err := native.InspectTLSHandshake(endpoint, native.TLSHandshakeOptions{
		VerificationName: "localhost", SNI: native.TLSSNISend, CAPEM: roots, Timeout: 5 * time.Second,
	}, func(conn *native.TLSConnection) error {
		live = conn
		request := "HEAD /health HTTP/1.1\r\nHost: localhost\r\n\r\n"
		if _, err := io.WriteString(conn, request); err != nil {
			return err
		}
		if err := conn.Flush(); err != nil {
			return err
		}
		response, err := http.ReadResponse(bufio.NewReader(conn), &http.Request{Method: http.MethodHead})
		if err != nil {
			return err
		}
		defer response.Body.Close()
		if response.StatusCode != http.StatusNoContent {
			return fmt.Errorf("unexpected HTTP status %d", response.StatusCode)
		}
		observed := <-seen
		if conn.Local != observed.client || conn.Peer != observed.listener || conn.Peer != endpoint {
			return fmt.Errorf("socket mismatch: got %s to %s, server observed %+v", conn.Local, conn.Peer, observed)
		}
		if !bytes.Equal(conn.Handshake.LeafDER, leaf.Certificate[0]) {
			return errors.New("callback evidence has a different leaf")
		}
		identityReads := tcpFixtureReads()[:2]
		fixture.mu.Lock()
		fixture.reads = append(fixture.reads, identityReads...)
		fixture.reads = append(fixture.reads, tcpFixtureRead{
			fmt.Sprintf("show sys connection cs-client-addr %s%%0 cs-client-port %d cs-server-addr %s%%0 cs-server-port %d protocol tcp",
				observed.client.Addr(), observed.client.Port(), observed.listener.Addr(), observed.listener.Port()),
			fmt.Sprintf("Sys::Connections\n%s %s any6.any 198.51.100.20:8443 tcp 6 (tmm: 1) none\nTotal records returned: 1",
				observed.client, observed.listener),
		})
		fixture.reads = append(fixture.reads, identityReads...)
		fixture.mu.Unlock()

		budget, err := conn.Remaining()
		if err != nil {
			return err
		}
		ctx, cancel := context.WithTimeout(t.Context(), budget)
		defer cancel()
		query := native.TCPTuple{
			Client:   model.NewDestination(conn.Local.Addr(), conn.Local.Port()).In(0),
			Listener: model.NewDestination(conn.Peer.Addr(), conn.Peer.Port()).In(0),
		}
		sample, err := driver.ExactTCPConnection(ctx, providers, identity, query)
		if err != nil {
			return err
		}
		if sample.Match != native.TCPUnique || sample.Connection == nil || sample.Query != query {
			return fmt.Errorf("unexpected sample: %+v", sample)
		}
		select {
		case <-closed:
			return errors.New("socket closed before inspection finished")
		default:
			return nil
		}
	})
	if err != nil || !bytes.Equal(result.LeafDER, leaf.Certificate[0]) {
		t.Fatalf("inspection returned %+v, %v", result, err)
	}
	live.Handshake.LeafDER[0] = 0
	if !bytes.Equal(result.LeafDER, leaf.Certificate[0]) {
		t.Fatal("returned and callback evidence share a leaf buffer")
	}
	select {
	case local := <-closed:
		if local != live.Local {
			t.Fatalf("closed socket %s, want %s", local, live.Local)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("verified socket did not close")
	}
	if _, err := live.Remaining(); !errors.Is(err, io.ErrClosedPipe) {
		t.Fatalf("expired scope returned %v", err)
	}
	if err := carrier.Close(); err != nil {
		t.Fatal(err)
	}
	if err := https.Close(); err != nil {
		t.Fatal(err)
	}
	fixture.mu.Lock()
	defer fixture.mu.Unlock()
	if fixture.read != 5 || fixture.logins != 1 || fixture.releases != 1 {
		t.Fatalf("got %d reads, %d logins and %d releases", fixture.read, fixture.logins, fixture.releases)
	}
}

func TestInspectTLSHandshakeCallbackSettlement(t *testing.T) {
	issuer, key := handshakeAuthority(t, "inspection trust root")
	target := httptest.NewUnstartedServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) {
		t.Error("unexpected application request")
	}))
	target.TLS = &tls.Config{Certificates: []tls.Certificate{handshakeLeaf(t, issuer, key)}}
	target.StartTLS()
	defer target.Close()
	endpoint := target.Listener.Addr().(*net.TCPAddr).AddrPort()
	options := native.TLSHandshakeOptions{
		VerificationName: "localhost", SNI: native.TLSSNIOmit,
		CAPEM: pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: issuer.Raw}), Timeout: 3 * time.Second,
	}

	refused := errors.New("application inspection refused")
	for _, tc := range []struct {
		name    string
		inspect func(*native.TLSConnection) error
		want    error
	}{
		{"refusal", func(*native.TLSConnection) error { return refused }, refused},
		{"panic", func(*native.TLSConnection) error { panic("callback") }, bigip.ErrInternal},
		{"goexit", func(*native.TLSConnection) error { runtime.Goexit(); return nil }, bigip.ErrInternal},
		{"nil", nil, bigip.ErrInvalid},
	} {
		t.Run(tc.name, func(t *testing.T) {
			result, err := native.InspectTLSHandshake(endpoint, options, tc.inspect)
			if !errors.Is(err, tc.want) || result.LeafDER != nil {
				t.Fatalf("inspection returned %+v, %v, want %v", result, err, tc.want)
			}
		})
	}
	wrongName := options
	wrongName.VerificationName = "other.example"
	_, err := native.InspectTLSHandshake(endpoint, wrongName, func(*native.TLSConnection) error {
		t.Error("trust refusal admitted callback")
		return nil
	})
	if !errors.Is(err, bigip.ErrIntegrity) {
		t.Fatalf("trust refusal returned %v", err)
	}

	nested, err := native.InspectTLSHandshake(endpoint, options, func(outer *native.TLSConnection) error {
		_, err := native.InspectTLSHandshake(endpoint, options, func(inner *native.TLSConnection) error {
			if outer.Local == inner.Local {
				return errors.New("nested scopes shared the same local address")
			}
			_, err := inner.Remaining()
			return err
		})
		if err != nil {
			return err
		}
		_, err = outer.Remaining()
		return err
	})
	if err != nil || len(nested.LeafDER) == 0 {
		t.Fatalf("nested inspection returned %+v, %v", nested, err)
	}

	late := options
	late.Timeout = 400 * time.Millisecond
	attempted := false
	result, err := native.InspectTLSHandshake(endpoint, late, func(conn *native.TLSConnection) error {
		attempted = true
		time.Sleep(late.Timeout)
		if _, err := conn.Remaining(); !errors.Is(err, bigip.ErrDeadline) {
			return fmt.Errorf("expired deadline returned %v", err)
		}
		return nil
	})
	if !attempted || !errors.Is(err, bigip.ErrDeadline) || result.LeafDER != nil {
		t.Fatalf("late inspection returned %+v, %v", result, err)
	}
}
