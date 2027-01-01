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
	made, held, err := driver.inventoryDriver(providers)
	if err != nil {
		return RestInventory{}, err
	}
	defer C.bigip_driver_free(made)
	defer C.bigip_providers_free(held)
	capture, err := inventoryCapture(ctx, made, held, request)
	if err != nil {
		return RestInventory{}, err
	}
	defer C.bigip_rest_inventory_free(capture)
	return copyRestInventory(capture), nil
}

func copyRestInventory(capture *C.bigip_rest_inventory) RestInventory {
	result := RestInventory{
		Authority:    goText(C.bigip_rest_inventory_authority(capture)),
		Member:       goText(C.bigip_rest_inventory_member(capture)),
		Version:      goText(C.bigip_rest_inventory_version(capture)),
		Build:        goText(C.bigip_rest_inventory_build(capture)),
		ReadAt:       time.UnixMilli(int64(C.bigip_rest_inventory_read_at_ms(capture))).UTC(),
		Observations: make([]*Observation, 0, C.bigip_rest_inventory_count(capture)),
	}
	for index := range C.bigip_rest_inventory_count(capture) {
		result.Observations = append(result.Observations, observation(C.bigip_rest_inventory_at(capture, index), false))
	}
	return result
}

func (driver RestDriver) inventoryDriver(providers Providers) (*C.bigip_driver, *C.bigip_providers, error) {
	made, err := driver.make("the device")
	if err != nil {
		return nil, nil, err
	}
	held := C.bigip_providers_in_memory()
	if err := providers.install(held); err != nil {
		C.bigip_providers_free(held)
		C.bigip_driver_free(made)
		return nil, nil, err
	}
	return made, held, nil
}

func (request InventoryRequest) native(args *memory) C.bigip_rest_inventory_request {
	return C.bigip_rest_inventory_request{
		authority:   args.text(request.Authority, "inventory authority"),
		kind:        args.text(request.Kind, "inventory kind"),
		partition:   args.text(request.Partition, "inventory partition"),
		fields:      args.texts(request.Fields, "inventory field"),
		field_count: C.size_t(len(request.Fields)),
		page_size:   C.size_t(request.PageSize),
		max_rows:    C.size_t(request.MaxRows),
	}
}

func inventoryCapture(ctx context.Context, driver *C.bigip_driver, providers *C.bigip_providers,
	request InventoryRequest) (*C.bigip_rest_inventory, error) {
	args := &memory{}
	input := (*C.bigip_rest_inventory_request)(args.alloc(C.sizeof_bigip_rest_inventory_request))
	*input = request.native(args)
	raw, err := wait(ctx, nil, args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_inventory_rest(driver, providers, input, call, (**C.bigip_rest_inventory)(unsafe.Pointer(out)), problem)
	})
	return (*C.bigip_rest_inventory)(raw), err
}

// InventorySnapshot holds one discovery view and its relationships. A capture
// may have finished at a different time from the other captures in the view.
type InventorySnapshot struct {
	h       *handle
	rows    View
	member  string
	version string
	build   string
	readAt  time.Time
}

// InventorySnapshot reads the requested projections and combines them into a
// native snapshot. Each projection has its own row budget. Use one authority
// and one physical member/build, with distinct object keys across captures.
// Close the snapshot after using its links. Observations remain readable.
func (driver RestDriver) InventorySnapshot(ctx context.Context, providers Providers,
	requests ...InventoryRequest) (*InventorySnapshot, error) {
	if len(requests) == 0 {
		return nil, argumentError("an inventory snapshot needs a capture")
	}
	made, held, err := driver.inventoryDriver(providers)
	if err != nil {
		return nil, err
	}
	defer C.bigip_driver_free(made)
	defer C.bigip_providers_free(held)

	captures := make([]*C.bigip_rest_inventory, 0, len(requests))
	defer func() {
		for _, capture := range captures {
			C.bigip_rest_inventory_free(capture)
		}
	}()
	for _, request := range requests {
		capture, err := inventoryCapture(ctx, made, held, request)
		if err != nil {
			return nil, err
		}
		captures = append(captures, capture)
	}
	args := &memory{}
	input := (**C.bigip_rest_inventory)(args.alloc(uintptr(len(captures)) * unsafe.Sizeof(captures[0])))
	copy(unsafe.Slice(input, len(captures)), captures)
	raw, err := wait(ctx, nil, args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_inventory_snapshot_new(input, C.size_t(len(captures)), call,
			(**C.bigip_inventory_snapshot)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return ownInventorySnapshot(raw), nil
}

func ownInventorySnapshot(raw unsafe.Pointer) *InventorySnapshot {
	ptr := (*C.bigip_inventory_snapshot)(raw)
	h := newHandle(raw, func(ptr unsafe.Pointer) { C.bigip_inventory_snapshot_free((*C.bigip_inventory_snapshot)(ptr)) })
	view := C.bigip_inventory_snapshot_view(ptr)
	snapshot := &InventorySnapshot{
		h:       h,
		member:  goText(C.bigip_inventory_snapshot_member(ptr)),
		version: goText(C.bigip_inventory_snapshot_version(ptr)),
		build:   goText(C.bigip_inventory_snapshot_build(ptr)),
		readAt:  time.UnixMilli(int64(C.bigip_inventory_snapshot_read_at_ms(ptr))).UTC(),
	}
	snapshot.rows.authority = goText(C.bigip_view_authority(view))
	snapshot.rows.observations = make([]*Observation, 0, C.bigip_view_count(view))
	for index := range C.bigip_view_count(view) {
		snapshot.rows.observations = append(snapshot.rows.observations, observation(C.bigip_view_at(view, index), false))
	}
	runtime.SetFinalizer(snapshot, (*InventorySnapshot).Close)
	return snapshot
}

// Close releases the native snapshot. Copied observations stay readable.
func (snapshot *InventorySnapshot) Close() error {
	snapshot.h.close()
	return nil
}

// Authority returns the configuration authority used for the captures.
func (snapshot *InventorySnapshot) Authority() string { return snapshot.rows.Authority() }

// Member returns the verified physical member identity.
func (snapshot *InventorySnapshot) Member() string { return snapshot.member }

// Version returns the BIG-IP software version verified around the captures.
func (snapshot *InventorySnapshot) Version() string { return snapshot.version }

// Build returns the BIG-IP software build verified around the captures.
func (snapshot *InventorySnapshot) Build() string { return snapshot.build }

// ReadAt is the start time of the oldest capture in the snapshot.
func (snapshot *InventorySnapshot) ReadAt() time.Time { return snapshot.readAt }

// Observations returns the objects in key order.
func (snapshot *InventorySnapshot) Observations() []*Observation { return snapshot.rows.Observations() }

// Get looks up the exact captured observation. A missing row does not prove absence.
func (snapshot *InventorySnapshot) Get(key Key) (*Observation, bool) { return snapshot.rows.Get(key) }

// Link follows one direct catalogue field in the same captured view, without
// a device request. An unresolved link returns a reason and a nil observation.
func (snapshot *InventorySnapshot) Link(source Key, field string) (*Observation, Reason, error) {
	ptr, ok := snapshot.h.use()
	if !ok {
		return nil, "", closedError("inventory snapshot")
	}
	defer snapshot.h.done()
	var args memory
	defer args.release()
	key, name := cKey(&args, source), args.text(field, "inventory link field")
	if args.err != nil {
		return nil, "", args.err
	}
	var target *C.bigip_observation
	var reason C.bigip_inventory_link
	var problem *C.bigip_error
	if C.bigip_inventory_snapshot_link((*C.bigip_inventory_snapshot)(ptr), key, name,
		&target, &reason, &problem) != C.BIGIP_SUCCEEDED {
		return nil, "", failure(problem)
	}
	switch reason {
	case C.BIGIP_INVENTORY_LINK_RESOLVED:
		row, _ := snapshot.Get(goKey(C.bigip_observation_key(target)))
		return row, "", nil
	case C.BIGIP_INVENTORY_LINK_NOT_CONFIGURED:
		return nil, NotConfigured, nil
	case C.BIGIP_INVENTORY_LINK_NOT_FOUND:
		return nil, NotFound, nil
	default:
		return nil, NotLoaded, nil
	}
}

// InventoryQuery selects one catalogue kind in an existing snapshot.
type InventoryQuery struct {
	Kind      string
	Partition string   // Empty includes all observed partitions.
	Fields    []string // Nil keeps all observed fields. An empty slice keeps identity and provenance.
}

// InventoryScan holds an indexed query over a pinned view. Close it when
// finished. It can outlive the snapshot that created it.
type InventoryScan struct {
	h *handle
}

// InventoryCursor resumes one exact scan. Close it when finished.
type InventoryCursor struct {
	h *handle
}

// InventoryPage owns its observations. A nil Next means the scan is
// exhausted. Use InventoryScan.HasCoverage to check source completeness.
type InventoryPage struct {
	Rows []*Observation
	Next *InventoryCursor
}

// Scan indexes a local query without contacting the device.
func (snapshot *InventorySnapshot) Scan(ctx context.Context, query InventoryQuery) (*InventoryScan, error) {
	ptr, ok := snapshot.h.use()
	if !ok {
		return nil, closedError("inventory snapshot")
	}
	defer snapshot.h.done()
	args := &memory{}
	input := (*C.bigip_inventory_query)(args.alloc(C.sizeof_bigip_inventory_query))
	*input = C.bigip_inventory_query{
		kind:           args.text(query.Kind, "inventory kind"),
		partition:      args.optional(query.Partition, "inventory partition"),
		fields:         args.texts(query.Fields, "inventory field"),
		field_count:    C.size_t(len(query.Fields)),
		project_fields: C.bool(query.Fields != nil),
	}
	raw, err := wait(ctx, nil, args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_inventory_snapshot_scan((*C.bigip_inventory_snapshot)(ptr), input, call,
			(**C.bigip_inventory_scan)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return newInventoryScan(raw), nil
}

func newInventoryScan(raw unsafe.Pointer) *InventoryScan {
	scan := &InventoryScan{h: newHandle(raw, func(ptr unsafe.Pointer) {
		C.bigip_inventory_scan_free((*C.bigip_inventory_scan)(ptr))
	})}
	runtime.SetFinalizer(scan, (*InventoryScan).Close)
	return scan
}

// Close releases this scan. Already returned observations remain readable.
func (scan *InventoryScan) Close() error {
	scan.h.close()
	return nil
}

// Close releases this continuation.
func (cursor *InventoryCursor) Close() error {
	cursor.h.close()
	return nil
}

// HasCoverage reports whether the source proved coverage for the query.
func (scan *InventoryScan) HasCoverage() (bool, error) {
	ptr, ok := scan.h.use()
	if !ok {
		return false, closedError("inventory scan")
	}
	defer scan.h.done()
	return bool(C.bigip_inventory_scan_has_coverage((*C.bigip_inventory_scan)(ptr))), nil
}

// SharesRevision reports whether both scans use the same pinned revision.
// A continuation still belongs only to the scan that produced it.
func (scan *InventoryScan) SharesRevision(other *InventoryScan) (bool, error) {
	first, ok := scan.h.use()
	if !ok {
		return false, closedError("inventory scan")
	}
	defer scan.h.done()
	second, ok := other.h.use()
	if !ok {
		return false, closedError("inventory scan")
	}
	defer other.h.done()
	return bool(C.bigip_inventory_scans_share_revision((*C.bigip_inventory_scan)(first),
		(*C.bigip_inventory_scan)(second))), nil
}

// Page reads up to limit observations. Pass nil to start at the beginning.
// A failed or cancelled page leaves after available for retry.
func (scan *InventoryScan) Page(ctx context.Context, limit uint, after *InventoryCursor) (InventoryPage, error) {
	ptr, ok := scan.h.use()
	if !ok {
		return InventoryPage{}, closedError("inventory scan")
	}
	defer scan.h.done()
	var cursor *C.bigip_inventory_cursor
	if after != nil {
		raw, ok := after.h.use()
		if !ok {
			return InventoryPage{}, closedError("inventory cursor")
		}
		defer after.h.done()
		cursor = (*C.bigip_inventory_cursor)(raw)
	}
	raw, err := wait(ctx, nil, &memory{}, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_inventory_scan_page((*C.bigip_inventory_scan)(ptr), C.size_t(limit), cursor, call,
			(**C.bigip_inventory_page)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return InventoryPage{}, err
	}
	page := (*C.bigip_inventory_page)(raw)
	defer C.bigip_inventory_page_free(page)
	count := C.bigip_inventory_page_count(page)
	result := InventoryPage{Rows: make([]*Observation, 0, count)}
	for index := range count {
		result.Rows = append(result.Rows, observation(C.bigip_inventory_page_at(page, index), false))
	}
	if next := C.bigip_inventory_page_next(page); next != nil {
		copy := C.bigip_inventory_cursor_copy(next)
		result.Next = &InventoryCursor{h: newHandle(unsafe.Pointer(copy), func(ptr unsafe.Pointer) {
			C.bigip_inventory_cursor_free((*C.bigip_inventory_cursor)(ptr))
		})}
		runtime.SetFinalizer(result.Next, (*InventoryCursor).Close)
	}
	return result, nil
}
