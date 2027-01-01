// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"net/netip"
	"unsafe"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

// PoolMemberEndpoint resolves a pool member's name and loaded address without
// another read. An invalid address means unresolved. The Boolean reports
// whether a port was present, including an explicit wildcard port of zero.
func (part Part) PoolMemberEndpoint() (model.Address, uint16, bool) {
	var args memory
	defer args.release()
	name := args.text(part.Name, "member name")
	var address *C.char
	if part.Observation != nil {
		if field, ok := part.Observation.Field("address"); ok && field.State == Known {
			address = args.text(field.Value.String(), "member address")
		}
	}
	if args.err != nil {
		return model.Address{}, 0, false
	}
	endpoint := C.bigip_pool_member_endpoint(name, address)
	if endpoint == nil {
		return model.Address{}, 0, false
	}
	defer C.bigip_endpoint_free(endpoint)
	var octets [16]byte
	for index, octet := range endpoint.ip_bytes {
		octets[index] = byte(octet)
	}
	var ip netip.Addr
	switch endpoint.family {
	case 4:
		ip = netip.AddrFrom4([4]byte(octets[:4]))
	case 6:
		ip = netip.AddrFrom16(octets)
	}
	resolved := model.NewAddress(ip)
	if endpoint.has_route_domain {
		resolved = resolved.In(model.RouteDomain(endpoint.route_domain))
	}
	return resolved, uint16(endpoint.port), endpoint.port_spelling != nil
}

// field copies a field that the library lends.
func field(source *C.bigip_field) Field {
	if source == nil {
		return Field{State: Unread}
	}
	return Field{Name: goText(source.name), State: FieldState(source.state), Value: value(&source.value)}
}

func observation(source *C.bigip_observation, retain bool) *Observation {
	key := C.bigip_observation_key(source)
	made := &Observation{
		key:    goKey(key),
		source: goText(C.bigip_observation_source(source)),
	}
	classification := C.bigip_observation_classification(source)
	made.classification = Classification{
		Kind:        ClassificationKind(classification.kind),
		Field:       goText(classification.field),
		Source:      goText(classification.source),
		Revision:    uint64(classification.revision),
		HasRevision: bool(classification.has_revision),
	}
	if retain {
		made.lent = unsafe.Pointer(source)
	}
	switch C.bigip_observation_presence(source) {
	case 1:
		made.presence = Present
	case 0:
		made.presence = Absent
	}
	var revision C.uint64_t
	if C.bigip_observation_revision(source, &revision) {
		made.revision, made.hasRevision = uint64(revision), true
	}
	for index := range C.bigip_observation_field_count(source) {
		item := C.bigip_observation_field_at(source, index)
		copied := field(item)
		made.fields = append(made.fields, copied)
		// A field that another driver gave has the name of that driver.
		if driver := goText(C.bigip_observation_field_source(source, item.name)); driver != "" && driver != made.source {
			if made.sources == nil {
				made.sources = map[string]string{}
			}
			made.sources[copied.Name] = driver
		}
	}
	for index := range C.bigip_observation_part_count(source) {
		made.parts = append(made.parts, Part{
			Name:        goText(C.bigip_observation_part_name(source, index)),
			Observation: observation(C.bigip_observation_part_at(source, index), retain),
		})
	}
	for index := C.size_t(0); ; index++ {
		name := C.bigip_observation_block_field_at(source, index)
		if name == nil {
			break
		}
		if made.blocks == nil {
			made.blocks = map[string][]*Observation{}
		}
		blocks := []*Observation{}
		for {
			block := C.bigip_observation_block_at(source, name, C.size_t(len(blocks)))
			if block == nil {
				break
			}
			blocks = append(blocks, observation(block, retain))
		}
		made.blocks[goText(name)] = blocks
	}
	return made
}
