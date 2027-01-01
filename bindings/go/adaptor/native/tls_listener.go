// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"context"
	"net/netip"
	"unsafe"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

// TLSListenerProbe specifies the direct TLS connection and the reviewed route domain.
type TLSListenerProbe struct {
	Endpoint    netip.AddrPort
	TLS         TLSHandshakeOptions
	RouteDomain model.RouteDomain
	LeafSHA256  *[32]byte
}

// TLSListenerObservation owns the serving handshake, actual socket addresses and exact TCP sample.
type TLSListenerObservation struct {
	Handshake TLSHandshakeObservation
	Local     netip.AddrPort
	Peer      netip.AddrPort
	Sample    TCPSample
}

// ObserveTLSListener verifies one TLS connection and checks its exact tuple while the
// socket remains open. The TLS handshake is bounded by the probe timeout and
// any earlier context deadline. Management reads also check cancellation.
// The probe sends no application data and withholds an absent or ambiguous match.
func (driver TmshDriver) ObserveTLSListener(ctx context.Context, providers Providers, expected profile.DeviceIdentity,
	selected TCPListenerScope, probe TLSListenerProbe) (TLSListenerObservation, error) {
	if err := ctx.Err(); err != nil {
		return TLSListenerObservation{}, err
	}
	if err := validateTLSProbe(probe.Endpoint, probe.TLS.Timeout); err != nil {
		return TLSListenerObservation{}, err
	}
	if driver.Connection == nil || driver.Connection.h == nil {
		return TLSListenerObservation{}, argumentError("the tmsh driver has no connection")
	}
	connection, ok := driver.Connection.h.use()
	if !ok {
		return TLSListenerObservation{}, closedError("connection")
	}
	defer driver.Connection.h.done()

	held := C.bigip_providers_in_memory()
	defer C.bigip_providers_free(held)
	if err := providers.install(held); err != nil {
		return TLSListenerObservation{}, err
	}
	kind := C.uint32_t(C.BIGIP_TCP_SCOPE_LOCAL_LISTENER)
	if selected.Owner != nil {
		kind = C.BIGIP_TCP_SCOPE_FLOATING_LISTENER
	}
	args := &memory{}
	scope := args.tcpScope(selected, kind)
	identity := args.tcpIdentity(expected)
	input := C.bigip_tls_listener_probe{
		endpoint:          args.text(probe.Endpoint.String(), "TLS endpoint"),
		verification_name: args.text(probe.TLS.VerificationName, "TLS verification name"),
		sni:               C.uint32_t(probe.TLS.SNI),
		route_domain:      C.uint32_t(probe.RouteDomain),
		ca_pem:            copyProbeBytes(args, probe.TLS.CAPEM),
		timeout_ms:        C.uint64_t(probe.TLS.Timeout.Milliseconds()),
	}
	if probe.LeafSHA256 != nil {
		input.leaf_sha256 = copyProbeBytes(args, probe.LeafSHA256[:])
	}
	raw, err := wait(ctx, nil, args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_connection_observe_tls_listener((*C.bigip_connection)(connection), held, &identity, &scope, &input,
			call, (**C.bigip_tls_listener_sample)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return TLSListenerObservation{}, err
	}
	observed := (*C.bigip_tls_listener_sample)(raw)
	defer C.bigip_tls_listener_sample_free(observed)
	var summary C.bigip_tls_listener_summary
	if !C.bigip_tls_listener_sample_get_summary(observed, &summary) {
		return TLSListenerObservation{}, tlsInspectionFault("missing native TLS listener observation")
	}
	handshake, err := tlsHandshakeObservation(summary.tls.handshake)
	if err != nil {
		return TLSListenerObservation{}, err
	}
	local, err := tlsSocketEndpoint(summary.tls.local)
	if err != nil {
		return TLSListenerObservation{}, err
	}
	peer, err := tlsSocketEndpoint(summary.tls.peer)
	if err != nil {
		return TLSListenerObservation{}, err
	}
	sample, err := copyTCPSample(summary.tcp)
	if err != nil {
		return TLSListenerObservation{}, err
	}
	return TLSListenerObservation{Handshake: handshake, Local: local, Peer: peer, Sample: sample}, nil
}
