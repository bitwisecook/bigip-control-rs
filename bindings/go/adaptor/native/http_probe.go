// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"math"
	"net/netip"
	"time"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

// HTTPProbeProtocol is the exact wire protocol to observe.
type HTTPProbeProtocol uint32

const (
	HTTPProbe10 HTTPProbeProtocol = C.BIGIP_HTTP_PROBE_HTTP10
	HTTPProbe11 HTTPProbeProtocol = C.BIGIP_HTTP_PROBE_HTTP11
	HTTPProbe2  HTTPProbeProtocol = C.BIGIP_HTTP_PROBE_HTTP2
	HTTPProbe3  HTTPProbeProtocol = C.BIGIP_HTTP_PROBE_HTTP3
)

// HTTPProbeMethod is one of the methods that can collect headers.
type HTTPProbeMethod uint32

const (
	HTTPProbeHead HTTPProbeMethod = C.BIGIP_HTTP_PROBE_HEAD
	HTTPProbeGet  HTTPProbeMethod = C.BIGIP_HTTP_PROBE_GET
)

// HTTPProbeTrust configures certificate verification. The zero value uses the
// SDK's public Web PKI bundle. Cleartext requires neither a CA nor a leaf pin.
type HTTPProbeTrust struct {
	Cleartext  bool
	CAPEM      []byte    // An exclusive PEM bundle when supplied.
	LeafSHA256 *[32]byte // Optional digest of the expected DER leaf.
}

// HTTPProbeRequest describes a single request to a literal network endpoint.
type HTTPProbeRequest struct {
	Vantage       string
	ScopeRevision string
	Endpoint      netip.AddrPort
	Authority     string
	Resource      string            // Origin-form resource, including an optional query. Empty means "/".
	Host          string            // Optional HTTP/1.x Host override.
	Protocol      HTTPProbeProtocol // Zero means HTTP/1.1.
	Method        HTTPProbeMethod   // Zero means HEAD.
	Trust         HTTPProbeTrust
	Timeout       time.Duration // Rounded down to whole milliseconds; at least one millisecond.
}

// HTTPProbeVerifiedTrust is the evidence from the actual response socket.
type HTTPProbeVerifiedTrust struct {
	Name        string
	LeafSHA256  [32]byte
	RootsSHA256 *[32]byte // Nil when the public Web PKI roots were used.
}

// HTTPProbeHeader is one retained response header. Duplicate fields remain separate.
type HTTPProbeHeader struct {
	Name, Value string
}

// HTTPProbeEvidence owns the returned HTTP and network evidence.
type HTTPProbeEvidence struct {
	Vantage           string
	ScopeRevision     string
	Endpoint          netip.AddrPort
	Authority         string
	Resource          string
	Host              string
	Peer              netip.AddrPort
	Local             netip.AddrPort // Invalid when the transport cannot report it.
	StartedAt         time.Time
	HeadersElapsed    time.Duration
	RequestedProtocol HTTPProbeProtocol
	ObservedProtocol  HTTPProbeProtocol
	Method            HTTPProbeMethod
	Verified          *HTTPProbeVerifiedTrust // Nil for cleartext.
	Status            uint16
	Headers           []HTTPProbeHeader
}

// ProbeHTTP performs one scoped HEAD or GET in process. All observed HTTP
// statuses are returned as evidence. Failures use the SDK error types.
// A probe never redirects, retries, or changes protocol.
func ProbeHTTP(request HTTPProbeRequest) (HTTPProbeEvidence, error) {
	if !request.Endpoint.IsValid() || request.Endpoint.Port() == 0 || request.Timeout < time.Millisecond {
		return HTTPProbeEvidence{}, argumentError("the HTTP probe needs a literal endpoint and positive millisecond timeout")
	}
	if len(request.Vantage) > 1024 || len(request.ScopeRevision) > 1024 ||
		len(request.Authority) > 260 || len(request.Resource) > 1024 ||
		len(request.Host) > 260 || len(request.Trust.CAPEM) > 64*1024 {
		return HTTPProbeEvidence{}, argumentError("HTTP probe input exceeds its byte limit")
	}
	if err := checkABI(); err != nil {
		return HTTPProbeEvidence{}, err
	}
	if request.Resource == "" {
		request.Resource = "/"
	}
	if request.Protocol == 0 {
		request.Protocol = HTTPProbe11
	}
	if request.Method == 0 {
		request.Method = HTTPProbeHead
	}
	var args memory
	defer args.release()
	text := func(value string) C.bigip_bytes {
		return C.bigip_bytes{
			data: (*C.uint8_t)(unsafe.Pointer(args.text(value, "HTTP probe text"))), length: C.size_t(len(value)),
		}
	}
	input := C.bigip_http_probe_request{
		vantage: text(request.Vantage), scope_revision: text(request.ScopeRevision),
		endpoint: text(request.Endpoint.String()), authority: text(request.Authority),
		resource: text(request.Resource), http_host: text(request.Host),
		ca_pem:     copyHTTPProbeBytes(&args, request.Trust.CAPEM),
		timeout_ms: C.uint64_t(request.Timeout.Milliseconds()), protocol: C.uint32_t(request.Protocol),
		method: C.uint32_t(request.Method), trust: C.BIGIP_HTTP_PROBE_TLS,
	}
	if request.Trust.Cleartext {
		input.trust = C.BIGIP_HTTP_PROBE_PLAIN
	}
	if request.Trust.LeafSHA256 != nil {
		input.leaf_sha256 = copyHTTPProbeBytes(&args, request.Trust.LeafSHA256[:])
	}
	if args.err != nil {
		return HTTPProbeEvidence{}, args.err
	}
	var evidence *C.bigip_http_probe_evidence
	var problem *C.bigip_error
	if C.bigip_http_probe_observe(&input, &evidence, &problem) != C.BIGIP_SUCCEEDED {
		return HTTPProbeEvidence{}, failure(problem)
	}
	defer C.bigip_http_probe_free(evidence)
	return goHTTPProbeEvidence(evidence)
}

// Runs through a struct containing C pointers only, even under cgo pointer checking.
func copyHTTPProbeBytes(args *memory, source []byte) C.bigip_bytes {
	if len(source) == 0 {
		return C.bigip_bytes{}
	}
	target := (*byte)(args.alloc(uintptr(len(source))))
	copy(unsafe.Slice(target, len(source)), source)
	return C.bigip_bytes{data: (*C.uint8_t)(target), length: C.size_t(len(source))}
}

func httpProbeFault() error {
	return &bigip.Error{Class: bigip.ClassInternal, Code: "bigip.go.fault", Message: "invalid native HTTP probe evidence"}
}

func goHTTPProbeEvidence(evidence *C.bigip_http_probe_evidence) (HTTPProbeEvidence, error) {
	var summary C.bigip_http_probe_summary
	if !C.bigip_http_probe_get_summary(evidence, &summary) {
		return HTTPProbeEvidence{}, httpProbeFault()
	}
	endpoint, endpointErr := netip.ParseAddrPort(string(bytesOf(summary.endpoint)))
	peer, peerErr := netip.ParseAddrPort(string(bytesOf(summary.peer)))
	if endpointErr != nil || peerErr != nil ||
		uint64(summary.headers_elapsed_seconds) > math.MaxInt64/uint64(time.Second) ||
		summary.headers_elapsed_nanoseconds >= C.uint32_t(time.Second) {
		return HTTPProbeEvidence{}, httpProbeFault()
	}
	elapsed := uint64(summary.headers_elapsed_seconds)*uint64(time.Second) + uint64(summary.headers_elapsed_nanoseconds)
	if elapsed > math.MaxInt64 {
		return HTTPProbeEvidence{}, httpProbeFault()
	}
	result := HTTPProbeEvidence{
		Vantage: string(bytesOf(summary.vantage)), ScopeRevision: string(bytesOf(summary.scope_revision)),
		Endpoint: endpoint, Authority: string(bytesOf(summary.authority)), Resource: string(bytesOf(summary.resource)),
		Host: string(bytesOf(summary.http_host)), Peer: peer,
		StartedAt:      time.Unix(int64(summary.started_at.seconds), int64(summary.started_at.nanoseconds)).UTC(),
		HeadersElapsed: time.Duration(elapsed), RequestedProtocol: HTTPProbeProtocol(summary.requested_protocol),
		ObservedProtocol: HTTPProbeProtocol(summary.observed_protocol), Method: HTTPProbeMethod(summary.method),
		Status: uint16(summary.status),
	}
	if summary.local.length != 0 {
		local, err := netip.ParseAddrPort(string(bytesOf(summary.local)))
		if err != nil {
			return HTTPProbeEvidence{}, httpProbeFault()
		}
		result.Local = local
	}
	switch summary.trust {
	case C.BIGIP_HTTP_PROBE_TLS:
		value := &HTTPProbeVerifiedTrust{Name: string(bytesOf(summary.verified_name))}
		if leaf := bytesOf(summary.leaf_sha256); len(leaf) == len(value.LeafSHA256) {
			copy(value.LeafSHA256[:], leaf)
		} else {
			return HTTPProbeEvidence{}, httpProbeFault()
		}
		if roots := bytesOf(summary.roots_sha256); len(roots) != 0 {
			if len(roots) != 32 {
				return HTTPProbeEvidence{}, httpProbeFault()
			}
			digest := [32]byte(roots)
			value.RootsSHA256 = &digest
		}
		result.Verified = value
	case C.BIGIP_HTTP_PROBE_PLAIN:
	default:
		return HTTPProbeEvidence{}, httpProbeFault()
	}
	result.Headers = make([]HTTPProbeHeader, int(C.bigip_http_probe_header_count(evidence)))
	for i := range result.Headers {
		var name, value C.bigip_bytes
		if !C.bigip_http_probe_get_header(evidence, C.size_t(i), &name, &value) {
			return HTTPProbeEvidence{}, httpProbeFault()
		}
		result.Headers[i] = HTTPProbeHeader{string(bytesOf(name)), string(bytesOf(value))}
	}
	return result, nil
}
