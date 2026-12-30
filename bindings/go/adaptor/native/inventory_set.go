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
	"runtime"
	"unsafe"
)

// InventoryScope names one collection from a fixed inventory plan.
type InventoryScope struct {
	Kind      string
	Partition string
}

func (scope InventoryScope) native(args *memory) C.bigip_inventory_scope {
	return C.bigip_inventory_scope{
		kind:      args.text(scope.Kind, "inventory kind"),
		partition: args.text(scope.Partition, "inventory partition"),
	}
}

// InventorySet holds a fixed plan and the REST connection to its physical
// member. Close the set when finished. Retained snapshots and projections
// stay available after the set closes.
type InventorySet struct {
	h *handle
}

// InventorySet captures distinct collections for one authority. Later
// refreshes reuse the same connection, field projections and row budgets.
func (driver RestDriver) InventorySet(ctx context.Context, providers Providers,
	requests ...InventoryRequest) (*InventorySet, error) {
	if len(requests) == 0 {
		return nil, argumentError("an inventory set needs a collection")
	}
	made, held, err := driver.inventoryDriver(providers)
	if err != nil {
		return nil, err
	}
	defer C.bigip_driver_free(made)
	defer C.bigip_providers_free(held)

	args := &memory{}
	count := len(requests)
	input := (*C.bigip_rest_inventory_request)(args.alloc(uintptr(count) * C.sizeof_bigip_rest_inventory_request))
	planned := unsafe.Slice(input, count)
	for index, request := range requests {
		planned[index] = request.native(args)
	}
	raw, err := wait(ctx, nil, args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_inventory_set(made, held, input, C.size_t(count), call,
			(**C.bigip_inventory_set)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	set := &InventorySet{h: newHandle(raw, func(ptr unsafe.Pointer) {
		C.bigip_inventory_set_free((*C.bigip_inventory_set)(ptr))
	})}
	runtime.SetFinalizer(set, (*InventorySet).Close)
	return set, nil
}

// Close releases this owner. Calls already using it retain their native handle.
func (set *InventorySet) Close() error {
	set.h.close()
	return nil
}

// Refresh rereads the selected collections and publishes one revision on
// success. An empty selection makes no device request. A failed or cancelled
// refresh leaves the previous revision intact. Concurrent calls may return
// an inventory-busy error while a refresh is in progress.
func (set *InventorySet) Refresh(ctx context.Context, scopes ...InventoryScope) error {
	ptr, ok := set.h.use()
	if !ok {
		return closedError("inventory set")
	}
	defer set.h.done()
	args := &memory{}
	count := len(scopes)
	var input *C.bigip_inventory_scope
	if count != 0 {
		input = (*C.bigip_inventory_scope)(args.alloc(uintptr(count) * C.sizeof_bigip_inventory_scope))
		selected := unsafe.Slice(input, count)
		for index, scope := range scopes {
			selected[index] = scope.native(args)
		}
	}
	_, err := wait(ctx, nil, args, func(call *C.bigip_call, _ *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_inventory_set_refresh((*C.bigip_inventory_set)(ptr), input, C.size_t(count), call, problem)
	})
	return err
}

// Snapshot returns an immutable view of the current revision without querying
// the device. Close it when finished using its native links and scans.
func (set *InventorySet) Snapshot(ctx context.Context) (*InventorySnapshot, error) {
	ptr, ok := set.h.use()
	if !ok {
		return nil, closedError("inventory set")
	}
	defer set.h.done()
	raw, err := wait(ctx, nil, &memory{}, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_inventory_set_snapshot((*C.bigip_inventory_set)(ptr), call,
			(**C.bigip_inventory_snapshot)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return ownInventorySnapshot(raw), nil
}

// Projection returns one collection's retained observations and capture time
// without querying the device.
func (set *InventorySet) Projection(scope InventoryScope) (RestInventory, error) {
	ptr, ok := set.h.use()
	if !ok {
		return RestInventory{}, closedError("inventory set")
	}
	defer set.h.done()
	var args memory
	defer args.release()
	input := scope.native(&args)
	if args.err != nil {
		return RestInventory{}, args.err
	}
	var capture *C.bigip_rest_inventory
	var problem *C.bigip_error
	if C.bigip_inventory_set_projection((*C.bigip_inventory_set)(ptr), &input, &capture, &problem) != C.BIGIP_SUCCEEDED {
		return RestInventory{}, failure(problem)
	}
	defer C.bigip_rest_inventory_free(capture)
	return copyRestInventory(capture), nil
}
