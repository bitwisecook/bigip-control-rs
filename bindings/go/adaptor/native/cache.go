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
	"fmt"
	"time"
	"unsafe"
)

// named gives a driver of the library its name, if it has one. If that fails,
// it frees the driver.
func named(driver *C.bigip_driver, name string) error {
	if name == "" {
		return nil
	}
	var args memory
	defer args.release()
	text := args.text(name, "driver name")
	if args.err != nil {
		C.bigip_driver_free(driver)
		return args.err
	}
	return option(driver, func(problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_set_name(driver, text, problem)
	})
}

// milliseconds gives an age to the library. Less than one millisecond is zero,
// which asks the device.
func milliseconds(age time.Duration) (C.uint64_t, error) {
	if age < 0 {
		return 0, argumentError("the maximum observation age must be non-negative")
	}
	return C.uint64_t(age.Milliseconds()), nil
}

// Names reads the key of each object of a catalogue kind, such as ltm/pool,
// without its settings. The device answers.
func (device *Device) Names(ctx context.Context, kind string) ([]Key, error) {
	return device.NamesKept(ctx, kind, 0)
}

// NamesKept reads the keys as [Device.Names] does. It allows an answer of the
// cache by the rule of [Device.LoadKept].
func (device *Device) NamesKept(ctx context.Context, kind string, maxAge time.Duration) ([]Key, error) {
	age, err := milliseconds(maxAge)
	if err != nil {
		return nil, err
	}
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	args := &memory{}
	name := args.text(kind, "kind")
	found, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_names_kept((*C.bigip_device)(ptr), name, age, call, (**C.bigip_keys)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	list := (*C.bigip_keys)(found)
	defer C.bigip_keys_free(list)
	keys := make([]Key, 0, int(C.bigip_keys_count(list)))
	for index := range C.bigip_keys_count(list) {
		keys = append(keys, goKey(C.bigip_keys_at(list, index)))
	}
	return keys, nil
}

// PresentCopy is the copy that traffic uses in the place of an original.
type PresentCopy struct {
	Key Key
	// Version is the digest of its state, which changes with each change of the
	// copy.
	Version string
}

// PresentCopy reads the copy that traffic uses in the place of a WAF policy or
// an access profile, after a change through a copy. It gives nil if traffic uses
// the object itself, or neither. The error bigip.copy.superseded tells that the
// records of the SDK do not name the one copy that traffic uses.
func (device *Device) PresentCopy(ctx context.Context, original Key) (*PresentCopy, error) {
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	args := &memory{}
	key := cKey(args, original)
	var version *C.char
	found, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_present_copy((*C.bigip_device)(ptr), key, call, (**C.bigip_key)(unsafe.Pointer(out)), &version, problem)
		})
	if err != nil || found == nil {
		return nil, err
	}
	copied := (*C.bigip_key)(found)
	defer C.bigip_key_free(copied)
	defer C.bigip_text_free(version)
	return &PresentCopy{Key: goKey(copied), Version: goText(version)}, nil
}

// CacheStatus is what a cache holds now.
type CacheStatus struct {
	// Entries is the number of answers that it keeps, and Bytes their
	// approximate size.
	Entries, Bytes int
	// Hits is the number of answers that it gave, and Misses the number of
	// questions that it asked the device.
	Hits, Misses uint64
	// Writes is the number of writes that run or are in doubt. While
	// there is one, the device answers.
	Writes int
}

func (status CacheStatus) String() string {
	return fmt.Sprintf("%d answers in %d bytes, %d given", status.Entries, status.Bytes, status.Hits)
}

// Caches gives the status of each cache in the driver of the device, with an
// inner cache before the outer one. It asks no device.
func (device *Device) Caches() ([]CacheStatus, error) {
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	defer device.h.done()
	var found *C.bigip_caches
	var problem *C.bigip_error
	if C.bigip_device_caches((*C.bigip_device)(ptr), &found, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	defer C.bigip_caches_free(found)
	caches := make([]CacheStatus, 0, int(C.bigip_caches_count(found)))
	for index := range C.bigip_caches_count(found) {
		cache := C.bigip_caches_at(found, index)
		caches = append(caches, CacheStatus{
			Entries: int(cache.entries), Bytes: int(cache.bytes),
			Hits: uint64(cache.hits), Misses: uint64(cache.misses), Writes: int(cache.writes),
		})
	}
	return caches, nil
}

// ClearCaches empties each cache of the device, for example after a change in
// the Configuration utility.
func (device *Device) ClearCaches() error {
	ptr, ok := device.h.use()
	if !ok {
		return closedError("device")
	}
	defer device.h.done()
	var problem *C.bigip_error
	if C.bigip_device_clear_caches((*C.bigip_device)(ptr), &problem) != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

// readAt gives the time of the oldest answer in a view of the library.
func readAt(view *C.bigip_view) time.Time {
	var stamp C.int64_t
	if !C.bigip_view_read_at(view, &stamp) {
		return time.Time{}
	}
	return time.UnixMilli(int64(stamp))
}
