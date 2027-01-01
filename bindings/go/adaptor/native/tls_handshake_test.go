// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bytes"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/pem"
	"errors"
	"math/big"
	"net"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"slices"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func handshakeAuthority(t *testing.T, name string) (*x509.Certificate, ed25519.PrivateKey) {
	t.Helper()
	public, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	template := &x509.Certificate{
		SerialNumber: big.NewInt(1),
		Subject:      pkix.Name{CommonName: name},
		NotBefore:    time.Now().Add(-time.Hour), NotAfter: time.Now().Add(time.Hour),
		KeyUsage: x509.KeyUsageCertSign, IsCA: true, BasicConstraintsValid: true,
	}
	der, err := x509.CreateCertificate(rand.Reader, template, template, public, private)
	if err != nil {
		t.Fatal(err)
	}
	cert, err := x509.ParseCertificate(der)
	if err != nil {
		t.Fatal(err)
	}
	return cert, private
}

func handshakeLeaf(t *testing.T, issuer *x509.Certificate, key ed25519.PrivateKey) tls.Certificate {
	t.Helper()
	public, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	template := &x509.Certificate{
		SerialNumber: big.NewInt(2),
		Subject:      pkix.Name{CommonName: "localhost"},
		DNSNames:     []string{"localhost"},
		NotBefore:    time.Now().Add(-time.Hour), NotAfter: time.Now().Add(time.Hour),
		KeyUsage: x509.KeyUsageDigitalSignature, ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
	}
	der, err := x509.CreateCertificate(rand.Reader, template, issuer, public, key)
	if err != nil {
		t.Fatal(err)
	}
	return tls.Certificate{Certificate: [][]byte{der}, PrivateKey: private}
}

func TestTLSHandshakeProbeCollectsServingEvidence(t *testing.T) {
	t.Setenv("PATH", "")
	issuer, key := handshakeAuthority(t, "private TLS root")
	unrelated, _ := handshakeAuthority(t, "other TLS root")
	leaf := handshakeLeaf(t, issuer, key)
	var requests atomic.Int32
	var seenMu sync.Mutex
	var seen []string
	server := httptest.NewUnstartedServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) {
		requests.Add(1)
	}))
	server.TLS = &tls.Config{
		Certificates: []tls.Certificate{leaf},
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
	options := native.TLSHandshakeOptions{
		VerificationName: "localhost", SNI: native.TLSSNISend,
		CAPEM: pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: issuer.Raw}), Timeout: 3 * time.Second,
	}
	start := time.Now()
	named, err := native.ProbeTLSHandshake(endpoint, options)
	if err != nil {
		t.Fatal(err)
	}
	options.SNI = native.TLSSNIOmit
	fallback, err := native.ProbeTLSHandshake(endpoint, options)
	if err != nil {
		t.Fatal(err)
	}
	root := sha256.Sum256(issuer.Raw)
	for _, observation := range []native.TLSHandshakeObservation{named, fallback} {
		if observation.Endpoint != endpoint || observation.VerifiedName != "localhost" ||
			observation.StartedAt.Before(start) || observation.StartedAt.After(time.Now()) ||
			observation.TrustRootsSHA256 != sha256.Sum256(root[:]) ||
			!bytes.Equal(observation.LeafDER, leaf.Certificate[0]) {
			t.Fatal("serving evidence does not match the observed connection")
		}
	}
	if named.SNI != native.TLSSNISend || fallback.SNI != native.TLSSNIOmit {
		t.Fatal("unexpected reported SNI mode")
	}
	named.LeafDER[0] = 0
	if !bytes.Equal(fallback.LeafDER, leaf.Certificate[0]) {
		t.Fatal("observations share a certificate buffer")
	}

	wrongName := options
	wrongName.VerificationName = "other.example"
	wrongCA := options
	wrongCA.CAPEM = pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: unrelated.Raw})
	for _, invalidTrust := range []native.TLSHandshakeOptions{wrongName, wrongCA} {
		_, err := native.ProbeTLSHandshake(endpoint, invalidTrust)
		var failure *bigip.Error
		if !errors.Is(err, bigip.ErrIntegrity) || !errors.As(err, &failure) ||
			failure.Code != "bigip.transport.certificate" {
			t.Fatalf("want a typed trust failure, got %v", err)
		}
	}

	invalidMode := options
	invalidMode.SNI = 0
	emptyRoots := options
	emptyRoots.CAPEM = nil
	shortTimeout := options
	shortTimeout.Timeout = time.Microsecond
	embeddedNUL := options
	embeddedNUL.VerificationName = "localhost\x00other.example"
	for _, invalid := range []native.TLSHandshakeOptions{invalidMode, emptyRoots, shortTimeout, embeddedNUL} {
		if _, err := native.ProbeTLSHandshake(endpoint, invalid); !errors.Is(err, bigip.ErrInvalid) {
			t.Fatalf("want an invalid argument error, got %v", err)
		}
	}
	if _, err := native.ProbeTLSHandshake(netip.AddrPort{}, options); !errors.Is(err, bigip.ErrInvalid) {
		t.Fatalf("want an invalid endpoint error, got %v", err)
	}

	seenMu.Lock()
	defer seenMu.Unlock()
	if !slices.Equal(seen, []string{"localhost", "", "", ""}) || requests.Load() != 0 {
		t.Fatalf("unexpected SNI or HTTP requests: %q, %d", seen, requests.Load())
	}
}

func TestTLSHandshakeProbeDeadline(t *testing.T) {
	issuer, _ := handshakeAuthority(t, "private TLS root")
	// The listening socket admits TCP into its backlog but sends no TLS reply.
	listener, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	endpoint := listener.Addr().(*net.TCPAddr).AddrPort()
	_, err = native.ProbeTLSHandshake(endpoint, native.TLSHandshakeOptions{
		VerificationName: "localhost",
		SNI:              native.TLSSNISend,
		CAPEM:            pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: issuer.Raw}),
		Timeout:          100 * time.Millisecond,
	})
	if !errors.Is(err, bigip.ErrDeadline) {
		t.Fatalf("want a probe deadline error, got %v", err)
	}
}
