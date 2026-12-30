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
)

// InventorySearch selects observations on one retained inventory revision.
type InventorySearch struct {
	Kind      string               // Empty searches all observed kinds.
	Partition string               // Empty searches all observed partitions.
	Criteria  []InventoryCriterion // At least one criterion; every criterion must match.
	Fields    []string             // Nil keeps all observed fields; an empty slice keeps identity and provenance.
}

// InventoryCriterion is a local predicate. Use the InventoryName, InventoryField
// and InventoryAddress constructors.
type InventoryCriterion struct {
	kind     C.bigip_inventory_criterion_type
	field    string
	text     string
	value    Value
	maxEdits uint8
	address  netip.Addr
	domain   InventoryDomain
}

// InventoryDomain selects the route domain as written by the source. Its zero
// value matches all domains.
type InventoryDomain struct {
	match C.bigip_inventory_domain_match
	id    uint32
}

// UnqualifiedInventoryDomain matches addresses without an explicit domain.
func UnqualifiedInventoryDomain() InventoryDomain {
	return InventoryDomain{match: C.BIGIP_INVENTORY_UNQUALIFIED_DOMAIN}
}

// ExactInventoryDomain matches the explicit domain number, including zero.
func ExactInventoryDomain(id uint32) InventoryDomain {
	return InventoryDomain{match: C.BIGIP_INVENTORY_EXACT_DOMAIN, id: id}
}

// InventoryName finds a case-insensitive substring or a name within maxEdits edits.
// A slash in text searches full paths. Otherwise, the criterion searches local names.
func InventoryName(text string, maxEdits uint8) InventoryCriterion {
	return InventoryCriterion{kind: C.BIGIP_INVENTORY_NAME, text: text, maxEdits: maxEdits}
}

// InventoryFieldEquals compares a catalogue field's typed value.
func InventoryFieldEquals(field string, value Value) InventoryCriterion {
	return InventoryCriterion{kind: C.BIGIP_INVENTORY_FIELD_EQUALS, field: field, value: value}
}

// InventoryFieldText finds text in a field or in a field's text list.
func InventoryFieldText(field, text string) InventoryCriterion {
	return InventoryCriterion{kind: C.BIGIP_INVENTORY_FIELD_TEXT_CONTAINS, field: field, text: text}
}

// InventoryFieldOpaque finds text in the original spelling of an opaque field.
func InventoryFieldOpaque(field, text string) InventoryCriterion {
	return InventoryCriterion{kind: C.BIGIP_INVENTORY_FIELD_OPAQUE_CONTAINS, field: field, text: text}
}

// InventoryFieldNull matches an explicitly reported null.
func InventoryFieldNull(field string) InventoryCriterion {
	return InventoryCriterion{kind: C.BIGIP_INVENTORY_FIELD_NULL, field: field}
}

// InventoryFieldUnset matches an explicit unset state.
func InventoryFieldUnset(field string) InventoryCriterion {
	return InventoryCriterion{kind: C.BIGIP_INVENTORY_FIELD_UNSET, field: field}
}

// InventoryAddress finds the IP in an observed address, endpoint or list. An
// empty field searches all observed fields. Supply the route domain separately.
func InventoryAddress(address netip.Addr, field string, domain InventoryDomain) InventoryCriterion {
	return InventoryCriterion{
		kind: C.BIGIP_INVENTORY_ADDRESS, field: field, address: address, domain: domain,
	}
}

func (criterion InventoryCriterion) native(args *memory) C.bigip_inventory_criterion {
	input := C.bigip_inventory_criterion{
		_type: criterion.kind,
		field: args.optional(criterion.field, "inventory field"),
	}
	switch criterion.kind {
	case C.BIGIP_INVENTORY_NAME, C.BIGIP_INVENTORY_FIELD_TEXT_CONTAINS, C.BIGIP_INVENTORY_FIELD_OPAQUE_CONTAINS:
		input.text = args.text(criterion.text, "inventory search text")
		input.max_edits = C.uint8_t(criterion.maxEdits)
	case C.BIGIP_INVENTORY_FIELD_EQUALS:
		value := (*C.bigip_data)(args.alloc(C.sizeof_bigip_data))
		*value = args.data(criterion.value)
		input.value = value
	case C.BIGIP_INVENTORY_ADDRESS:
		if !criterion.address.IsValid() || criterion.address.Zone() != "" {
			args.fail("inventory address needs an IP without a zone")
		}
		input.text = args.text(criterion.address.String(), "inventory IP")
		input.domain = criterion.domain.match
		input.route_domain = C.uint32_t(criterion.domain.id)
	}
	return input
}

// Search queries this revision without another device request. The returned
// scan can outlive the snapshot. Its coverage and exhausted cursor are independent.
func (snapshot *InventorySnapshot) Search(ctx context.Context, query InventorySearch) (*InventoryScan, error) {
	ptr, ok := snapshot.h.use()
	if !ok {
		return nil, closedError("inventory snapshot")
	}
	defer snapshot.h.done()
	args := &memory{}
	input := (*C.bigip_inventory_search_query)(args.alloc(C.sizeof_bigip_inventory_search_query))
	*input = C.bigip_inventory_search_query{
		kind:            args.optional(query.Kind, "inventory kind"),
		partition:       args.optional(query.Partition, "inventory partition"),
		criterion_count: C.size_t(len(query.Criteria)),
		fields:          args.texts(query.Fields, "inventory field"),
		field_count:     C.size_t(len(query.Fields)),
		project_fields:  C.bool(query.Fields != nil),
	}
	if len(query.Criteria) != 0 {
		criteria := unsafe.Slice(
			(*C.bigip_inventory_criterion)(args.alloc(uintptr(len(query.Criteria))*C.sizeof_bigip_inventory_criterion)),
			len(query.Criteria),
		)
		for index, criterion := range query.Criteria {
			criteria[index] = criterion.native(args)
		}
		input.criteria = &criteria[0]
	}
	raw, err := wait(ctx, nil, args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_inventory_snapshot_search((*C.bigip_inventory_snapshot)(ptr), input, call,
			(**C.bigip_inventory_scan)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return newInventoryScan(raw), nil
}
