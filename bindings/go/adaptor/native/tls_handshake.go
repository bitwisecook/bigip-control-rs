// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"bytes"
	"net/netip"
	"runtime/cgo"
	"time"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

// TLSSNIMode controls whether the probe sends its verification name as SNI.
type TLSSNIMode uint32

const (
	TLSSNISend TLSSNIMode = C.BIGIP_TLS_SNI_SEND // Exercise selection with the given DNS name.
	TLSSNIOmit TLSSNIMode = C.BIGIP_TLS_SNI_OMIT // Exercise selection without SNI.
)

// TLSHandshakeOptions specifies one direct connection to a serving listener.
type TLSHandshakeOptions struct {
	VerificationName string        // DNS name to verify in either SNI mode.
	SNI              TLSSNIMode    // An explicit choice of sending or omitting SNI.
	CAPEM            []byte        // The only PEM trust roots to use.
	Timeout          time.Duration // Handshake and inspection limit, rounded down to whole milliseconds.
}

// TLSHandshakeObservation owns the serving certificate and trust evidence.
type TLSHandshakeObservation struct {
	Endpoint         netip.AddrPort
	VerifiedName     string
	SNI              TLSSNIMode
	StartedAt        time.Time
	TrustRootsSHA256 [32]byte // Fingerprint of the explicit CA root set.
	LeafDER          []byte   // The certificate returned by the peer.
}

// ProbeTLSHandshake performs one fresh, verified TLS handshake to a literal
// endpoint. It sends no application data. The timeout must be at least one
// millisecond. Use errors.Is with the [bigip] error sentinels to handle failure.
// The observation does not attribute a shared endpoint to a physical member.
func ProbeTLSHandshake(endpoint netip.AddrPort, options TLSHandshakeOptions) (TLSHandshakeObservation, error) {
	return performTLSHandshake(endpoint, options, nil)
}

func validateTLSHandshake(endpoint netip.AddrPort, options TLSHandshakeOptions) error {
	if !endpoint.IsValid() || endpoint.Port() == 0 {
		return argumentError("the TLS endpoint needs a valid address and nonzero port")
	}
	if options.Timeout < time.Millisecond {
		return argumentError("the TLS timeout must be at least one millisecond")
	}
	if err := checkABI(); err != nil {
		return err
	}

	return nil
}

func performTLSHandshake(endpoint netip.AddrPort, options TLSHandshakeOptions, inspection *tlsInspection) (TLSHandshakeObservation, error) {
	if err := validateTLSHandshake(endpoint, options); err != nil {
		return TLSHandshakeObservation{}, err
	}

	var args memory
	defer args.release()
	address := args.text(endpoint.String(), "TLS endpoint")
	name := args.text(options.VerificationName, "TLS verification name")
	if args.err != nil {
		return TLSHandshakeObservation{}, args.err
	}
	// The synchronous C call reads the PEM and finishes before it returns.
	// cgo pins the byte backing array for the call, and the library retains none of it.
	roots := C.bigip_bytes{
		data:   (*C.uint8_t)(unsafe.Pointer(unsafe.SliceData(options.CAPEM))),
		length: C.size_t(len(options.CAPEM)),
	}
	var observation *C.bigip_tls_handshake
	var problem *C.bigip_error
	timeout := C.uint64_t(options.Timeout.Milliseconds())
	var status C.bigip_result
	if inspection == nil {
		status = C.bigip_tls_probe_handshake(address, name, C.uint32_t(options.SNI), roots,
			timeout, &observation, &problem)
	} else {
		held := cgo.NewHandle(inspection)
		defer held.Delete()
		status = C.bigip_go_tls_inspect(address, name, C.uint32_t(options.SNI), roots,
			timeout, C.uintptr_t(held), &observation, &problem)
	}
	if status != C.BIGIP_SUCCEEDED {
		err := failure(problem)
		if inspection != nil && inspection.err != nil {
			return TLSHandshakeObservation{}, inspection.err
		}
		return TLSHandshakeObservation{}, err
	}
	defer C.bigip_tls_handshake_free(observation)
	var summary C.bigip_tls_handshake_summary
	if !C.bigip_tls_handshake_get_summary(observation, &summary) {
		return TLSHandshakeObservation{}, &bigip.Error{
			Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "invalid native TLS handshake observation",
		}
	}
	return tlsHandshakeObservation(summary)
}

func tlsHandshakeObservation(summary C.bigip_tls_handshake_summary) (TLSHandshakeObservation, error) {
	if summary.trust_roots_sha256.length != 32 || summary.trust_roots_sha256.data == nil ||
		summary.leaf_der.length == 0 || summary.leaf_der.data == nil {
		return TLSHandshakeObservation{}, tlsInspectionFault("invalid native TLS handshake observation")
	}

	observedEndpoint, err := netip.ParseAddrPort(C.GoString(summary.endpoint))
	if err != nil {
		return TLSHandshakeObservation{}, &bigip.Error{
			Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "invalid native TLS handshake endpoint",
		}
	}
	result := TLSHandshakeObservation{
		Endpoint:     observedEndpoint,
		VerifiedName: C.GoString(summary.verified_name),
		SNI:          TLSSNIMode(summary.sni),
		StartedAt:    time.Unix(int64(summary.started_at.seconds), int64(summary.started_at.nanoseconds)).UTC(),
		LeafDER:      bytes.Clone(unsafe.Slice((*byte)(summary.leaf_der.data), int(summary.leaf_der.length))),
	}
	copy(result.TrustRootsSHA256[:], unsafe.Slice((*byte)(summary.trust_roots_sha256.data), 32))
	return result, nil
}
