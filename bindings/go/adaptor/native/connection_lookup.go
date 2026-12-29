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

// LookupConnections reads one scoped connection table from the physical member.
// A reply outside the requested scope or row budget returns an error. The
// operation honours ctx and returns Go-owned copies of the observations.
func (driver RestDriver) LookupConnections(ctx context.Context, providers Providers, query profile.ConnectionLookup) (profile.ConnectionLookupSample, error) {
	var args memory
	defer args.release()
	request, err := connectionLookupRequest(&args, query)
	if err != nil {
		return profile.ConnectionLookupSample{}, err
	}
	made, err := driver.make("the device")
	if err != nil {
		return profile.ConnectionLookupSample{}, err
	}
	defer C.bigip_driver_free(made)

	held := C.bigip_providers_in_memory()
	defer C.bigip_providers_free(held)
	if err := providers.install(held); err != nil {
		return profile.ConnectionLookupSample{}, err
	}
	raw, err := wait(ctx, nil, &args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_lookup_connections(made, held, request, call,
			(**C.bigip_connection_lookup_sample)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return profile.ConnectionLookupSample{}, err
	}
	sample := (*C.bigip_connection_lookup_sample)(raw)
	defer C.bigip_connection_lookup_sample_free(sample)
	return connectionLookupSample(sample)
}

func connectionLookupRequest(args *memory, query profile.ConnectionLookup) (*C.bigip_connection_lookup, error) {
	count := len(query.Endpoints)
	if count < 1 || count > 4 || query.MaxRows <= 0 {
		return nil, argumentError("a connection lookup needs one to four endpoint selectors and a positive row budget")
	}
	filters := (*C.bigip_connection_filter)(args.alloc(uintptr(count) * C.sizeof_bigip_connection_filter))
	slots := unsafe.Slice(filters, count)
	index := 0
	for end, match := range query.Endpoints {
		if match.IP.Zone() != "" {
			return nil, argumentError("a connection filter uses a BIG-IP route domain instead of an IP zone")
		}
		filter := &slots[index]
		filter.end = C.bigip_connection_end(end)
		switch {
		case match.IP.Is4():
			filter.endpoint.family = 4
			address := match.IP.As4()
			copy(unsafe.Slice((*byte)(unsafe.Pointer(&filter.endpoint.ip_bytes[0])), 4), address[:])
		case match.IP.Is6():
			filter.endpoint.family = 6
			address := match.IP.As16()
			copy(unsafe.Slice((*byte)(unsafe.Pointer(&filter.endpoint.ip_bytes[0])), 16), address[:])
		}
		if match.RouteDomain != nil {
			filter.endpoint.has_route_domain = true
			filter.endpoint.route_domain = C.uint32_t(*match.RouteDomain)
		}
		if match.Port != nil {
			filter.endpoint.has_port = true
			filter.endpoint.port = C.uint16_t(*match.Port)
		}
		index++
	}
	request := (*C.bigip_connection_lookup)(args.alloc(C.sizeof_bigip_connection_lookup))
	request.filters = filters
	request.filter_count = C.size_t(count)
	request.max_rows = C.size_t(query.MaxRows)
	return request, nil
}

func connectionLookupSample(sample *C.bigip_connection_lookup_sample) (profile.ConnectionLookupSample, error) {
	var info C.bigip_connection_lookup_info
	if !C.bigip_connection_lookup_sample_info(sample, &info) {
		return profile.ConnectionLookupSample{}, connectionLookupFault()
	}
	result := profile.ConnectionLookupSample{
		Device: profile.DeviceIdentity{
			Member: lookupText(info.device.member), Version: lookupText(info.device.version), Build: lookupText(info.device.build),
		},
		Query: profile.ConnectionLookup{
			Endpoints: make(map[profile.ConnectionEnd]profile.EndpointMatch, int(info.filter_count)),
			MaxRows:   int(info.max_rows),
		},
		Connections: make([]profile.Connection, int(info.count)),
	}
	if info.has_read_started_at {
		result.ReadStartedAt = new(time.Unix(int64(info.read_started_seconds), int64(info.read_started_nanoseconds)).UTC())
	}
	if info.has_warning {
		result.Warning = new(lookupText(info.warning))
	}
	for i := C.size_t(0); i < info.filter_count; i++ {
		var filter C.bigip_connection_filter
		if !C.bigip_connection_lookup_sample_filter(sample, i, &filter) {
			return profile.ConnectionLookupSample{}, connectionLookupFault()
		}
		endpoint := lookupEndpoint(filter.endpoint)
		result.Query.Endpoints[profile.ConnectionEnd(filter.end)] = profile.EndpointMatch{
			IP: endpoint.IP, RouteDomain: endpoint.RouteDomain, Port: endpoint.Port,
		}
	}
	for i := range result.Connections {
		var row C.bigip_connection_row
		if !C.bigip_connection_lookup_sample_row(sample, C.size_t(i), &row) {
			return profile.ConnectionLookupSample{}, connectionLookupFault()
		}
		result.Connections[i] = lookupRow(row)
	}
	return result, nil
}

func connectionLookupFault() error {
	return &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "the library returned an incomplete connection lookup sample"}
}

func lookupText(text C.bigip_bytes) string {
	return string(unsafe.Slice((*byte)(unsafe.Pointer(text.data)), int(text.length)))
}

func lookupEndpoint(endpoint C.bigip_connection_endpoint) profile.ConnectionEndpoint {
	var result profile.ConnectionEndpoint
	switch endpoint.family {
	case 4:
		result.IP = netip.AddrFrom4(*(*[4]byte)(unsafe.Pointer(&endpoint.ip_bytes[0])))
	case 6:
		result.IP = netip.AddrFrom16(*(*[16]byte)(unsafe.Pointer(&endpoint.ip_bytes[0])))
	}
	if endpoint.has_route_domain {
		result.RouteDomain = new(model.RouteDomain(endpoint.route_domain))
	}
	if endpoint.has_port {
		result.Port = new(uint16(endpoint.port))
	}
	return result
}

func lookupCounter(value C.bigip_optional_counter) *uint64 {
	if value.present {
		return new(uint64(value.value))
	}
	return nil
}

func lookupCounters(leg C.bigip_leg_counters) profile.LegCounters {
	return profile.LegCounters{
		BytesReceived: lookupCounter(leg.bytes_received), BytesSent: lookupCounter(leg.bytes_sent),
		PacketsReceived: lookupCounter(leg.packets_received), PacketsSent: lookupCounter(leg.packets_sent),
	}
}

func lookupRow(row C.bigip_connection_row) profile.Connection {
	result := profile.Connection{
		Client: lookupEndpoint(row.client), Listener: lookupEndpoint(row.listener),
		ClientLeg: lookupCounters(row.client_leg), OriginLeg: lookupCounters(row.origin_leg),
		IdleSeconds: lookupCounter(row.idle_seconds), TMM: lookupCounter(row.tmm),
	}
	if row.appliance.family != 0 {
		result.Appliance = new(lookupEndpoint(row.appliance))
	}
	if row.origin.family != 0 {
		result.Origin = new(lookupEndpoint(row.origin))
	}
	if row.ip_protocol.present {
		result.IPProtocol = new(uint8(row.ip_protocol.value))
	}
	if row.has_slot {
		result.Slot = new(lookupText(row.slot))
	}
	return result
}
