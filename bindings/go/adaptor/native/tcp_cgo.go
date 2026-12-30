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
	"time"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

var (
	_ [TCPAbsent]struct{}    = [C.BIGIP_TCP_MATCH_ABSENT]struct{}{}
	_ [TCPUnique]struct{}    = [C.BIGIP_TCP_MATCH_UNIQUE]struct{}{}
	_ [TCPAmbiguous]struct{} = [C.BIGIP_TCP_MATCH_AMBIGUOUS]struct{}{}
)

// ExactTCPConnection reads the exact tuple through the native tmsh
// connection and checks physical identity and running build on both sides.
func (driver TmshDriver) ExactTCPConnection(ctx context.Context, providers Providers, expected profile.DeviceIdentity, query TCPTuple) (TCPSample, error) {
	return driver.readTCP(ctx, providers, expected, query, TCPListenerScope{}, C.BIGIP_TCP_SCOPE_EXACT)
}

// OwnedTCPConnection also requires a protected management carrier and
// verifies that the pinned member owns the reviewed floating group on both
// sides of the lookup.
func (driver TmshDriver) OwnedTCPConnection(ctx context.Context, providers Providers, expected profile.DeviceIdentity, query TCPTuple, owner TCPOwnerScope) (TCPSample, error) {
	return driver.readTCP(ctx, providers, expected, query, TCPListenerScope{Owner: &owner}, C.BIGIP_TCP_SCOPE_OWNER)
}

// ListenerTCPConnection verifies the named virtual and virtual address and
// their local-only or floating ownership before and after the exact lookup.
// Selector attribution is independent when multiple virtuals share an endpoint.
func (driver TmshDriver) ListenerTCPConnection(ctx context.Context, providers Providers, expected profile.DeviceIdentity, query TCPTuple, scope TCPListenerScope) (TCPSample, error) {
	kind := C.uint32_t(C.BIGIP_TCP_SCOPE_LOCAL_LISTENER)
	if scope.Owner != nil {
		kind = C.BIGIP_TCP_SCOPE_FLOATING_LISTENER
	}
	return driver.readTCP(ctx, providers, expected, query, scope, kind)
}

func (driver TmshDriver) readTCP(ctx context.Context, providers Providers, expected profile.DeviceIdentity, query TCPTuple, selected TCPListenerScope, kind C.uint32_t) (TCPSample, error) {
	if driver.Connection == nil || driver.Connection.h == nil {
		return TCPSample{}, argumentError("the tmsh driver has no connection")
	}
	if err := checkABI(); err != nil {
		return TCPSample{}, err
	}
	connection, ok := driver.Connection.h.use()
	if !ok {
		return TCPSample{}, closedError("connection")
	}
	defer driver.Connection.h.done()

	// The native read only uses credentials and has no journal.
	held := C.bigip_providers_in_memory()
	defer C.bigip_providers_free(held)
	if err := providers.install(held); err != nil {
		return TCPSample{}, err
	}
	args := &memory{}
	scope := args.tcpScope(selected, kind)
	identity := args.tcpIdentity(expected)
	tuple := C.bigip_tcp_tuple{
		client:   args.tcpEndpoint(query.Client),
		listener: args.tcpEndpoint(query.Listener),
	}
	raw, err := wait(ctx, nil, args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_connection_read_tcp((*C.bigip_connection)(connection), held, &identity, &tuple, &scope, call,
			(**C.bigip_tcp_sample)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return TCPSample{}, err
	}
	sample := (*C.bigip_tcp_sample)(raw)
	defer C.bigip_tcp_sample_free(sample)
	return copyTCPSample(sample)
}

func (args *memory) tcpScope(selected TCPListenerScope, kind C.uint32_t) C.bigip_tcp_scope {
	scope := C.bigip_tcp_scope{kind: kind}
	if kind == C.BIGIP_TCP_SCOPE_LOCAL_LISTENER || kind == C.BIGIP_TCP_SCOPE_FLOATING_LISTENER {
		scope.virtual_server = args.text(string(selected.VirtualServer), "virtual server")
		scope.virtual_address = args.text(string(selected.VirtualAddress), "virtual address")
	}
	if owner := selected.Owner; owner != nil {
		members := make([]string, len(owner.Members))
		for i, name := range owner.Members {
			members[i] = string(name)
		}
		scope.owner = (*C.bigip_tcp_owner_scope)(args.alloc(unsafe.Sizeof(C.bigip_tcp_owner_scope{})))
		*scope.owner = C.bigip_tcp_owner_scope{
			group:        args.text(string(owner.Group), "traffic group"),
			local:        args.text(string(owner.Local), "local CM device"),
			members:      args.texts(members, "CM member"),
			member_count: C.size_t(len(members)),
		}
	}
	return scope
}

func (args *memory) tcpIdentity(expected profile.DeviceIdentity) C.bigip_tcp_identity {
	return C.bigip_tcp_identity{
		member:  args.text(expected.Member, "physical member"),
		version: args.text(expected.Version, "TMOS version"),
		build:   args.text(expected.Build, "TMOS build"),
	}
}

func (args *memory) tcpEndpoint(value model.Destination) C.bigip_tcp_endpoint {
	domain, present := value.RouteDomain()
	return C.bigip_tcp_endpoint{
		address:          args.text(value.Addr().String(), "TCP address"),
		route_domain:     C.uint32_t(domain),
		port:             C.uint16_t(value.Port()),
		has_route_domain: C.bool(present),
	}
}

func copyTCPEndpoint(value C.bigip_tcp_endpoint) (model.Destination, error) {
	ip, err := netip.ParseAddr(goText(value.address))
	if err != nil {
		return model.Destination{}, malformedTCPSample("endpoint address")
	}
	endpoint := model.NewDestination(ip, uint16(value.port))
	if value.has_route_domain {
		endpoint = endpoint.In(model.RouteDomain(value.route_domain))
	}
	return endpoint, nil
}

func optionalTCPEndpoint(value C.bigip_tcp_endpoint) (*model.Destination, error) {
	if value.address == nil {
		return nil, nil
	}
	endpoint, err := copyTCPEndpoint(value)
	if err != nil {
		return nil, err
	}
	return &endpoint, nil
}

func copyTCPTuple(value C.bigip_tcp_tuple) (TCPTuple, error) {
	client, err := copyTCPEndpoint(value.client)
	if err != nil {
		return TCPTuple{}, err
	}
	listener, err := copyTCPEndpoint(value.listener)
	if err != nil {
		return TCPTuple{}, err
	}
	return TCPTuple{Client: client, Listener: listener}, nil
}

func copyTCPSample(sample *C.bigip_tcp_sample) (TCPSample, error) {
	var summary C.bigip_tcp_sample_summary
	if !C.bigip_tcp_sample_get_summary(sample, &summary) {
		return TCPSample{}, malformedTCPSample("summary")
	}
	query, err := copyTCPTuple(summary.query)
	if err != nil {
		return TCPSample{}, err
	}
	result := TCPSample{
		Device: profile.DeviceIdentity{
			Member: goText(summary.device.member), Version: goText(summary.device.version), Build: goText(summary.device.build),
		},
		Query:      query,
		ObservedAt: time.Unix(int64(summary.observed_at.seconds), int64(summary.observed_at.nanoseconds)).UTC(),
		Match:      TCPMatch(summary.match), Count: uint64(summary.count),
	}
	switch result.Match {
	case TCPAbsent, TCPAmbiguous:
		return result, nil
	case TCPUnique:
		var row C.bigip_tcp_connection_row
		if !C.bigip_tcp_sample_get_row(sample, &row) {
			return TCPSample{}, malformedTCPSample("unique row")
		}
		client, err := copyTCPTuple(row.client_side)
		if err != nil {
			return TCPSample{}, err
		}
		source, err := optionalTCPEndpoint(row.translated_source)
		if err != nil {
			return TCPSample{}, err
		}
		origin, err := optionalTCPEndpoint(row.origin)
		if err != nil {
			return TCPSample{}, err
		}
		result.Connection = &TCPConnection{ClientSide: client, TranslatedSource: source, Origin: origin}
		return result, nil
	default:
		return TCPSample{}, malformedTCPSample("match outcome")
	}
}

func malformedTCPSample(part string) error {
	return &bigip.Error{
		Code: "bigip.go.fault", Class: bigip.ClassInternal,
		Message: "the native TCP sample did not supply a valid " + part,
	}
}
