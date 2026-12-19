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

// Device is a device of an adaptor.
type Device struct {
	h         *handle
	authority string
}

// Close frees the device. A transaction that it gave stays usable.
func (device *Device) Close() error {
	device.h.close()
	return nil
}

// Authority returns the authority of the device.
func (device *Device) Authority() string { return device.authority }

// Key returns the key of an object of a catalogue kind, such as ltm/pool. It
// checks the kind, and does no I/O.
func (device *Device) Key(kind, path string) (Key, error) {
	ptr, ok := device.h.use()
	if !ok {
		return Key{}, closedError("device")
	}
	defer device.h.done()
	var args memory
	defer args.release()
	key := cKey(ptr, &args, Key{Kind: kind, Name: path})
	if args.err != nil {
		return Key{}, args.err
	}
	return Key{Kind: goText(C.bigip_key_kind(key)), Name: goText(C.bigip_key_name(key))}, nil
}

// cKey makes the key of the library. The memory frees it. A failure is the
// error of the memory.
func cKey(device unsafe.Pointer, args *memory, key Key) *C.bigip_key {
	kind, name := args.text(key.Kind, "kind"), args.text(key.Name, "name")
	if args.err != nil {
		return nil
	}
	var made *C.bigip_key
	var problem *C.bigip_error
	if C.bigip_device_key((*C.bigip_device)(device), kind, name, &made, &problem) != C.BIGIP_SUCCEEDED {
		args.err = failure(problem)
		return nil
	}
	args.cleanup = append(args.cleanup, func() { C.bigip_key_free(made) })
	return made
}

// Load loads objects into a view.
func (device *Device) Load(ctx context.Context, options LoadOptions) (*View, error) {
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	args := &memory{}
	settings := (*C.bigip_load_options)(args.alloc(C.sizeof_bigip_load_options))
	settings.kind = args.optional(options.Kind, "kind")
	settings.whole = C.bool(options.Whole)
	if len(options.Keys) != 0 {
		keys := unsafe.Slice((**C.bigip_key)(args.alloc(uintptr(len(options.Keys))*unsafe.Sizeof((*C.bigip_key)(nil)))), len(options.Keys))
		for index, key := range options.Keys {
			keys[index] = cKey(ptr, args, key)
		}
		settings.keys, settings.key_count = &keys[0], C.size_t(len(keys))
	}
	settings.follow, settings.follow_count = args.texts(options.Follow, "follow path"), C.size_t(len(options.Follow))
	found, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			settings.call = call
			return C.bigip_device_load((*C.bigip_device)(ptr), settings, (**C.bigip_view)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	loaded := (*C.bigip_view)(found)
	// The view keeps the view of the library for an adoption that names it.
	view := &View{
		authority: goText(C.bigip_view_authority(loaded)),
		native:    &libraryView{h: newHandle(found, func(p unsafe.Pointer) { C.bigip_view_free((*C.bigip_view)(p)) })},
	}
	runtime.SetFinalizer(view, (*View).Close)
	for index := range C.bigip_view_count(loaded) {
		view.observations = append(view.observations, observation(C.bigip_view_at(loaded, index)))
	}
	// The library gives one entry for each other driver of a field, in order.
	for index := range C.bigip_view_difference_count(loaded) {
		entry := C.bigip_view_difference_at(loaded, index)
		key := Key{Kind: goText(C.bigip_key_kind(entry.key)), Name: goText(C.bigip_key_name(entry.key))}
		name, source := goText(entry.field), goText(entry.kept_source)
		other := SourceField{Source: goText(entry.source), Field: field(entry.other)}
		if last := len(view.differences) - 1; last >= 0 && view.differences[last].Key == key &&
			view.differences[last].Field == name && view.differences[last].Source == source {
			view.differences[last].Others = append(view.differences[last].Others, other)
			continue
		}
		difference := SourceDifference{Key: key, Field: name, Source: source, Others: []SourceField{other}}
		if entry.kept != nil {
			kept := field(entry.kept)
			difference.Kept = &kept
		}
		view.differences = append(view.differences, difference)
	}
	for _, observed := range view.observations {
		observed.attach(view.differences)
	}
	return view, nil
}

// Transaction returns a transaction on the device. An empty request ID lets the
// library make one. It does no I/O.
func (device *Device) Transaction(requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_transaction(ptr, id, made, problem)
	})
}

// Restore returns a transaction from the stored form of a preview, which
// [Transaction.Stored] gave. Qualify reads the device again.
func (device *Device) Restore(stored []byte) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		text := args.text(string(stored), "stored preview")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_restore(ptr, text, made, problem)
	})
}

func (device *Device) transaction(create func(*C.bigip_device, *memory, **C.bigip_transaction, **C.bigip_error) C.bigip_result) (*Transaction, error) {
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	var args memory
	defer args.release()
	var made *C.bigip_transaction
	var problem *C.bigip_error
	if create((*C.bigip_device)(ptr), &args, &made, &problem) != C.BIGIP_SUCCEEDED {
		device.h.done()
		if args.err != nil {
			return nil, args.err
		}
		return nil, failure(problem)
	}
	// The transaction keeps the device for its keys, until it is freed.
	held := device.h
	tx := &Transaction{
		h: newHandle(unsafe.Pointer(made), func(p unsafe.Pointer) {
			C.bigip_transaction_free((*C.bigip_transaction)(p))
			held.done()
		}),
		device:    held,
		requestID: goText(C.bigip_transaction_request_id(made)),
	}
	runtime.SetFinalizer(tx, (*Transaction).Close)
	return tx, nil
}
