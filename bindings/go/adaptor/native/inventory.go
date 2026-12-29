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
	"time"
	"unsafe"
)

// InventoryRequest projects one catalogue kind in an exact partition.
type InventoryRequest struct {
	Authority string
	Kind      string
	Partition string
	Fields    []string // Empty requests identity and generation only.
	PageSize  uint     // Positive row limit per REST exchange, up to 500.
	MaxRows   uint     // Positive total row budget.
}

// RestInventory holds a bounded projection from one running member. The
// observations are owned by Go and can be used after the connection closes.
type RestInventory struct {
	Authority    string
	Member       string
	Version      string
	Build        string
	ReadAt       time.Time
	Observations []*Observation
}

// Inventory reads selected fields for discovery. An omitted object does not
// prove absence, and a result beyond MaxRows returns an error.
func (driver RestDriver) Inventory(ctx context.Context, providers Providers, request InventoryRequest) (RestInventory, error) {
	made, err := driver.make("the device")
	if err != nil {
		return RestInventory{}, err
	}
	defer C.bigip_driver_free(made)

	held := C.bigip_providers_in_memory()
	defer C.bigip_providers_free(held)
	if err := providers.install(held); err != nil {
		return RestInventory{}, err
	}
	args := &memory{}
	input := (*C.bigip_rest_inventory_request)(args.alloc(C.sizeof_bigip_rest_inventory_request))
	*input = C.bigip_rest_inventory_request{
		authority:   args.text(request.Authority, "inventory authority"),
		kind:        args.text(request.Kind, "inventory kind"),
		partition:   args.text(request.Partition, "inventory partition"),
		fields:      args.texts(request.Fields, "inventory field"),
		field_count: C.size_t(len(request.Fields)),
		page_size:   C.size_t(request.PageSize),
		max_rows:    C.size_t(request.MaxRows),
	}
	raw, err := wait(ctx, nil, args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_inventory_rest(made, held, input, call, (**C.bigip_rest_inventory)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return RestInventory{}, err
	}
	snapshot := (*C.bigip_rest_inventory)(raw)
	defer C.bigip_rest_inventory_free(snapshot)
	result := RestInventory{
		Authority:    goText(C.bigip_rest_inventory_authority(snapshot)),
		Member:       goText(C.bigip_rest_inventory_member(snapshot)),
		Version:      goText(C.bigip_rest_inventory_version(snapshot)),
		Build:        goText(C.bigip_rest_inventory_build(snapshot)),
		ReadAt:       time.UnixMilli(int64(C.bigip_rest_inventory_read_at_ms(snapshot))).UTC(),
		Observations: make([]*Observation, 0, C.bigip_rest_inventory_count(snapshot)),
	}
	for index := range C.bigip_rest_inventory_count(snapshot) {
		result.Observations = append(result.Observations, observation(C.bigip_rest_inventory_at(snapshot, index), false))
	}
	return result, nil
}
