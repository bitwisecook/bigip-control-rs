// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"crypto/tls"
	"encoding/json"
	"encoding/pem"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"strings"
	"sync"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

type tcpFixtureRead struct {
	command string
	stdout  string
}

const (
	tcpFixtureMember = "baseMac:02:00:00:00:00:01"
	tcpFixtureGroup  = "/Common/floating"
	tcpFixtureLocal  = "/Common/traffic-group-local-only"
)

func tcpFixtureAddress(group string) tcpFixtureRead {
	return tcpFixtureRead{
		"cd / ; list ltm virtual-address /Common/192.0.2.2 address mask spanning traffic-group",
		"ltm virtual-address /Common/192.0.2.2 {\n address 192.0.2.2\n mask 255.255.255.255\n" +
			" spanning disabled\n traffic-group " + group + "\n}",
	}
}

func tcpFixtureReads() []tcpFixtureRead {
	identity := []tcpFixtureRead{
		{"list /cm device recursive self-device base-mac", "cm device /Common/local {\n base-mac 02:00:00:00:00:01\n self-device true\n}"},
		{"show sys version", "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n"},
	}
	owner := tcpFixtureRead{"cd / ; show cm traffic-group /Common/floating field-fmt",
		"cm traffic-group /Common/floating:/Common/local {\n traffic-group /Common/floating\n device-name /Common/local\n failover-state active\n}\n" +
			"cm traffic-group /Common/floating:/Common/peer {\n traffic-group /Common/floating\n device-name /Common/peer\n failover-state standby\n}"}
	virtual := tcpFixtureRead{"cd / ; list ltm virtual /Common/listener destination ip-protocol mask",
		"ltm virtual /Common/listener {\n destination /Common/192.0.2.2:443\n ip-protocol tcp\n mask 255.255.255.255\n}"}
	partition := tcpFixtureRead{"cd / ; list auth partition Common default-route-domain",
		"auth partition Common {\n default-route-domain 0\n}"}
	table := func(domain uint32, rows ...string) tcpFixtureRead {
		return tcpFixtureRead{
			fmt.Sprintf("show sys connection cs-client-addr 192.0.2.1%%%d cs-client-port 51000 cs-server-addr 192.0.2.2%%%d cs-server-port 443 protocol tcp", domain, domain),
			fmt.Sprintf("Sys::Connections\n%s\nTotal records returned: %d", strings.Join(rows, "\n"), len(rows)),
		}
	}
	row := "192.0.2.1:51000 192.0.2.2:443 any6.any 198.51.100.20:8443 tcp 6 (tmm: 1) none"
	translated := strings.Replace(row, "any6.any", "198.51.100.10%0:62000", 1)
	local := []tcpFixtureRead{virtual, tcpFixtureAddress(tcpFixtureLocal), partition}
	floating := []tcpFixtureRead{virtual, tcpFixtureAddress(tcpFixtureGroup), partition, owner}
	var reads []tcpFixtureRead
	for _, part := range [][]tcpFixtureRead{
		identity, {table(4294967295)}, identity,
		identity, {owner, table(0, row, translated), owner}, identity,
		identity, local, {table(0, row)}, local, identity,
		identity, floating, {table(0, translated)}, floating, identity,
		identity, local, {table(0, row), virtual, tcpFixtureAddress(tcpFixtureGroup)},
	} {
		reads = append(reads, part...)
	}
	return reads
}

type tcpFixture struct {
	t        *testing.T
	mu       sync.Mutex
	reads    []tcpFixtureRead
	read     int
	logins   int
	releases int
}

func (fixture *tcpFixture) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	fixture.mu.Lock()
	defer fixture.mu.Unlock()
	w.Header().Set("Content-Type", "application/json")
	answer := func(body any) {
		if err := json.NewEncoder(w).Encode(body); err != nil {
			fixture.t.Error(err)
		}
	}
	switch {
	case r.Method == http.MethodPost && r.URL.Path == "/mgmt/shared/authn/login":
		var credentials map[string]string
		if err := json.NewDecoder(r.Body).Decode(&credentials); err != nil ||
			credentials["username"] != "reader" || credentials["password"] != "fixture" {
			http.Error(w, "unexpected account or password", http.StatusUnauthorized)
			return
		}
		fixture.logins++
		answer(map[string]any{"token": map[string]any{
			"token": "tcp-fixture", "timeout": 1200, "kind": "shared:authz:tokens:authtokenitemstate",
		}})
	case r.Method == http.MethodDelete && r.URL.Path == "/mgmt/shared/authz/tokens/tcp-fixture":
		fixture.releases++
		answer(map[string]string{"token": "tcp-fixture"})
	case r.Method == http.MethodPost && r.URL.Path == "/mgmt/tm/util/bash" && r.Header.Get("X-F5-Auth-Token") == "tcp-fixture":
		var args struct {
			Command     string
			UtilCmdArgs string
		}
		if err := json.NewDecoder(r.Body).Decode(&args); err != nil || args.Command != "run" || fixture.read >= len(fixture.reads) {
			http.Error(w, "unexpected request", http.StatusBadRequest)
			return
		}
		step := fixture.reads[fixture.read]
		script := "( tmsh -q -c '" + step.command + "' ) 2>&1; printf '\\n__bigip_shell_status=%s\\n' \"$?\""
		expected := `-c "` + strings.NewReplacer(`\`, `\\`, `"`, `\"`).Replace(script) + `"`
		if args.UtilCmdArgs != expected {
			fixture.t.Errorf("request %d: got %q, want %q", fixture.read, args.UtilCmdArgs, expected)
			http.Error(w, "unexpected native command", http.StatusBadRequest)
			return
		}
		fixture.read++
		answer(map[string]string{
			"kind": "tm:util:bash:runstate", "command": "run",
			"commandResult": step.stdout + "\n__bigip_shell_status=0\n",
		})
	default:
		fixture.t.Errorf("unexpected management request %s %s", r.Method, r.URL.Path)
		http.Error(w, "unexpected management request", http.StatusBadRequest)
	}
}

func TestTCPConnectionEvidence(t *testing.T) {
	t.Setenv("PATH", "")
	issuer, key := handshakeAuthority(t, "TCP fixture trust root")
	leaf := handshakeLeaf(t, issuer, key)
	fixture := &tcpFixture{t: t, reads: tcpFixtureReads()}
	server := httptest.NewUnstartedServer(fixture)
	server.TLS = &tls.Config{Certificates: []tls.Certificate{leaf}}
	server.StartTLS()
	defer server.Close()
	_, port, err := net.SplitHostPort(server.Listener.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	roots := pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: issuer.Raw})
	https := connection(t)(native.HTTPS(net.JoinHostPort("localhost", port), "reader", native.TLSOptions{CAPEM: roots}))
	carrier := connection(t)(native.ShellOverREST(https))
	driver := native.TmshDriver{Connection: carrier}
	providers := native.Providers{Credentials: func(context.Context, string, string) ([]byte, error) {
		return []byte("fixture"), nil
	}}
	ctx, stop := context.WithTimeout(t.Context(), 10*time.Second)
	defer stop()
	identity := profile.DeviceIdentity{Member: tcpFixtureMember, Version: "21.1.0.4", Build: "0.0.3"}
	query := func(domain model.RouteDomain) native.TCPTuple {
		return native.TCPTuple{
			Client:   model.NewDestination(netip.MustParseAddr("192.0.2.1"), 51000).In(domain),
			Listener: model.NewDestination(netip.MustParseAddr("192.0.2.2"), 443).In(domain),
		}
	}
	owner := native.TCPOwnerScope{Group: tcpFixtureGroup, Local: "/Common/local", Members: []model.ObjectPath{"/Common/local", "/Common/peer"}}
	local := native.TCPListenerScope{VirtualServer: "/Common/listener", VirtualAddress: "/Common/192.0.2.2"}
	floating := local
	floating.Owner = &owner

	exact, err := driver.ExactTCPConnection(ctx, providers, identity, query(4294967295))
	if err != nil || exact.Match != native.TCPAbsent || exact.Count != 0 || exact.Connection != nil || exact.Query != query(4294967295) {
		t.Fatalf("exact returned %+v, %v", exact, err)
	}
	owned, err := driver.OwnedTCPConnection(ctx, providers, identity, query(0), owner)
	if err != nil || owned.Match != native.TCPAmbiguous || owned.Count != 2 || owned.Connection != nil {
		t.Fatalf("owned returned %+v, %v", owned, err)
	}
	sample, err := driver.ListenerTCPConnection(ctx, providers, identity, query(0), local)
	if err != nil || sample.Match != native.TCPUnique || sample.Count != 1 || sample.Connection == nil {
		t.Fatalf("local listener returned %+v, %v", sample, err)
	}
	selected, err := driver.ListenerTCPConnection(ctx, providers, identity, query(0), floating)
	if err != nil || selected.Connection == nil || selected.Connection.TranslatedSource == nil ||
		selected.Connection.TranslatedSource.Port() != 62000 {
		t.Fatalf("floating listener returned %+v, %v", selected, err)
	}
	if domain, ok := selected.Connection.TranslatedSource.RouteDomain(); !ok || domain != 0 {
		t.Fatalf("translated source lost the explicit domain: %+v", selected.Connection.TranslatedSource)
	}
	if _, err := driver.ListenerTCPConnection(ctx, providers, identity, query(0), local); !errors.Is(err, bigip.ErrStale) {
		t.Fatalf("listener drift returned %v", err)
	}
	duplicate := owner
	duplicate.Members = []model.ObjectPath{owner.Local, owner.Local}
	if _, err := driver.OwnedTCPConnection(ctx, providers, identity, query(0), duplicate); !errors.Is(err, bigip.ErrInvalid) {
		t.Fatalf("duplicate peers returned %v", err)
	}
	invalid := local
	invalid.VirtualServer += "\x00"
	if _, err := driver.ListenerTCPConnection(ctx, providers, identity, query(0), invalid); !errors.Is(err, bigip.ErrInvalid) {
		t.Fatalf("embedded NUL returned %v", err)
	}
	cancelled, cancel := context.WithCancel(ctx)
	cancel()
	if _, err := driver.ExactTCPConnection(cancelled, providers, identity, query(0)); !errors.Is(err, context.Canceled) {
		t.Fatalf("cancelled read returned %v", err)
	}

	if err := carrier.Close(); err != nil {
		t.Fatal(err)
	}
	if err := https.Close(); err != nil {
		t.Fatal(err)
	}
	row := sample.Connection
	if sample.Device != identity || sample.Query != query(0) || sample.ObservedAt.IsZero() ||
		row.ClientSide.Client != model.NewDestination(netip.MustParseAddr("192.0.2.1"), 51000) ||
		row.ClientSide.Listener != model.NewDestination(netip.MustParseAddr("192.0.2.2"), 443) ||
		row.TranslatedSource != nil || row.Origin == nil ||
		row.Origin.Addr() != netip.MustParseAddr("198.51.100.20") || row.Origin.Port() != 8443 {
		t.Fatalf("unexpected retained row: %+v, %+v", sample, row)
	}
	if _, present := row.Origin.RouteDomain(); present {
		t.Fatalf("unreported route domain became present: %+v", row.Origin)
	}
	fixture.mu.Lock()
	defer fixture.mu.Unlock()
	if fixture.read != len(fixture.reads) || fixture.logins != 1 || fixture.releases != 1 {
		t.Fatalf("got %d/%d reads, %d logins and %d token releases", fixture.read, len(fixture.reads), fixture.logins, fixture.releases)
	}
	t.Logf("%d protected reads, all result states, zero dispatch for invalid or cancelled reads", fixture.read)
}
