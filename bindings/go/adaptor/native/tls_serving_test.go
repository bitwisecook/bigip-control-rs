// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"crypto/sha256"
	"crypto/tls"
	"encoding/hex"
	"encoding/pem"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"runtime"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func TestObserveTLSServing(t *testing.T) {
	t.Setenv("PATH", "")
	issuer, key := handshakeAuthority(t, "rollout root")
	unrelated, _ := handshakeAuthority(t, "other root")
	current := handshakeLeaf(t, issuer, key)
	expected := handshakeLeaf(t, issuer, key)
	roots := pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: issuer.Raw})
	otherRoots := pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: unrelated.Raw})
	trust, err := native.TLSServingTrustRevision(roots)
	rootDigest := sha256.Sum256(issuer.Raw)
	trustDigest := sha256.Sum256(rootDigest[:])
	if err != nil || trust != hex.EncodeToString(trustDigest[:]) {
		t.Fatalf("trust revision = %q, %v", trust, err)
	}

	var requests atomic.Int32
	var seenMu sync.Mutex
	var seen []string
	server := httptest.NewUnstartedServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) {
		requests.Add(1)
	}))
	server.TLS = &tls.Config{
		Certificates: []tls.Certificate{current},
		GetConfigForClient: func(hello *tls.ClientHelloInfo) (*tls.Config, error) {
			seenMu.Lock()
			defer seenMu.Unlock()
			seen = append(seen, hello.ServerName)
			return nil, nil
		},
	}
	server.StartTLS()
	defer server.Close()
	endpoint := server.Listener.Addr().(*net.TCPAddr).AddrPort()
	scope := strings.Repeat("a", 64)
	selector := strings.Repeat("b", 64)
	named := native.TLSServingPath{
		Member: "lab2", Listener: "/Common/shop", Selector: native.TLSSelectorIRule,
		SelectorObject: "/Common/choose", ServerName: "localhost",
	}
	fallback := native.TLSServingPath{Member: named.Member, Listener: named.Listener, Selector: native.TLSSelectorDefaultProfile}
	start := uint64(time.Now().Unix())
	wantDigest := sha256.Sum256(expected.Certificate[0])
	observedDigest := sha256.Sum256(current.Certificate[0])
	request := native.TLSRollout{
		Generation: "order-1", ScopeRevision: scope,
		ExpectedLeaf:      native.TLSLeafIdentity{Serial: "2", SHA256: hex.EncodeToString(wantDigest[:])},
		EvidenceNotBefore: start, LeafExpiresAt: start + 60, MaxEvidenceAge: 60,
		Required: []native.TLSRequiredSelection{
			{Path: named, SelectorDigest: selector, VerificationName: "localhost", TrustRevision: trust},
			{Path: fallback, SelectorDigest: selector, VerificationName: "localhost", TrustRevision: trust},
		},
	}
	var retained *native.TLSConnection
	attribute := func(conn *native.TLSConnection) (native.TLSAttribution, error) {
		retained = conn
		if conn.Peer != endpoint || conn.Local.Port() == conn.Peer.Port() {
			return native.TLSAttribution{}, errors.New("unexpected live socket tuple")
		}
		if _, err := conn.Remaining(); err != nil {
			return native.TLSAttribution{}, err
		}
		return native.TLSAttribution{Member: named.Member, SelectorDigest: selector}, nil
	}

	var proofs []native.TLSHandshakeProof
	for _, path := range []native.TLSServingPath{named, fallback} {
		proof, err := native.ObserveTLSServing(request, path, endpoint, roots, 3*time.Second, attribute)
		if err != nil || proof.Path != path || !proof.ChainVerified || !proof.FreshHandshake ||
			proof.VerifiedName != "localhost" || proof.TrustRevision != trust ||
			proof.Leaf == nil || proof.Leaf.Serial != "2" || proof.Leaf.SHA256 != hex.EncodeToString(observedDigest[:]) {
			t.Fatalf("observed %+v, %v", proof, err)
		}
		if _, err := retained.Remaining(); !errors.Is(err, io.ErrClosedPipe) {
			t.Fatalf("retained socket operation should fail: %v", err)
		}
		proofs = append(proofs, proof)
	}
	verify := func(proofs []native.TLSHandshakeProof, want native.TLSSelectionStatus) {
		t.Helper()
		now := uint64(time.Now().Unix())
		inventory := native.TLSConfiguredInventory{ScopeRevision: scope, Complete: true}
		for _, path := range []native.TLSServingPath{named, fallback} {
			inventory.Selections = append(inventory.Selections, native.TLSConfiguredSelection{
				Path: path, ObservedAt: now, SelectorDigest: selector, Leaf: &request.ExpectedLeaf,
			})
		}
		report, err := native.VerifyTLSRollout(request, inventory, proofs, now)
		if err != nil || len(report.Selections) != 2 || report.Selections[0].Status != want ||
			report.Complete != (want == native.TLSSelectionVerified) {
			t.Fatalf("verification = %+v, %v, want %v", report, err, want)
		}
	}
	verify(proofs, native.TLSSelectionWrongServedLeaf)
	request.ExpectedLeaf = *proofs[0].Leaf
	verify(proofs, native.TLSSelectionVerified)

	unknown, err := native.ObserveTLSServing(request, named, endpoint, roots, 3*time.Second,
		func(*native.TLSConnection) (native.TLSAttribution, error) { return native.TLSAttribution{}, nil })
	if err != nil || unknown.ServingMember != "" || unknown.SelectorDigest != "" {
		t.Fatalf("unknown attribution = %+v, %v", unknown, err)
	}
	verify([]native.TLSHandshakeProof{unknown, proofs[1]}, native.TLSSelectionUnverifiedMember)

	refusal := errors.New("attribution refused")
	for _, callback := range []struct {
		fn   func(*native.TLSConnection) (native.TLSAttribution, error)
		want error
	}{
		{func(*native.TLSConnection) (native.TLSAttribution, error) { return native.TLSAttribution{}, refusal }, refusal},
		{func(*native.TLSConnection) (native.TLSAttribution, error) { panic("fixture panic") }, bigip.ErrInternal},
		{func(*native.TLSConnection) (native.TLSAttribution, error) {
			runtime.Goexit()
			return native.TLSAttribution{}, nil
		}, bigip.ErrInternal},
	} {
		got, err := native.ObserveTLSServing(request, fallback, endpoint, roots, 3*time.Second, callback.fn)
		if !errors.Is(err, callback.want) || got.Leaf != nil {
			t.Fatalf("callback failure = %+v, %v, want %v", got, err, callback.want)
		}
	}
	unexpected := func(*native.TLSConnection) (native.TLSAttribution, error) {
		t.Error("untrusted or out-of-scope connection admitted the callback")
		return native.TLSAttribution{}, nil
	}
	if _, err := native.ObserveTLSServing(request, fallback, endpoint, otherRoots, 3*time.Second, unexpected); !errors.Is(err, bigip.ErrIntegrity) {
		t.Fatalf("wrong roots returned %v", err)
	}
	unscoped := named
	unscoped.Member = "lab3"
	if _, err := native.ObserveTLSServing(request, unscoped, endpoint, roots, 3*time.Second, unexpected); !errors.Is(err, bigip.ErrInvalid) {
		t.Fatalf("out-of-scope path returned %v", err)
	}
	seenMu.Lock()
	defer seenMu.Unlock()
	if !slices.Equal(seen, []string{"localhost", "", "localhost", "", "", "", ""}) || requests.Load() != 0 {
		t.Fatalf("unexpected SNI or HTTP requests: %q, %d", seen, requests.Load())
	}
}
