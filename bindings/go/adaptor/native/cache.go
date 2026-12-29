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

// CachedDriver is a driver with a cache in front of another driver, which can
// be a [DriverList] or another cache.
//
// [Device.Load] and [Device.Names] can use an answer that is less than MaxAge
// old. A write, its readback, an adoption and a recovery always read from the
// device. The data is in memory only, and has no secret value. A cache never
// keeps the answers of an archive.
type CachedDriver struct {
	Driver Driver
	// MaxAge is the longest time that the cache keeps an answer.
	MaxAge time.Duration
	// MaxBytes is the approximate limit of the memory. Zero is 64 MiB.
	MaxBytes int
}

// DriverList is one driver from the drivers of one device, in order, such as
// REST and then tmsh. A read uses the first driver that answers, and the next
// driver gives the fields that the first does not give. A write goes through
// the first driver that can carry it. A list can hold caches and other lists.
type DriverList []Driver

func (driver CachedDriver) make(authority string) (*C.bigip_driver, error) {
	if driver.Driver == nil {
		return nil, argumentError("the cache of " + authority + " has no driver")
	}
	if driver.MaxAge < 0 || driver.MaxBytes < 0 {
		return nil, argumentError("a limit of the cache of " + authority + " is less than zero")
	}
	inner, err := driver.Driver.make(authority)
	if err != nil {
		return nil, err
	}
	defer C.bigip_driver_free(inner)
	options := C.bigip_cache_options{max_age_ms: milliseconds(driver.MaxAge), max_bytes: C.size_t(driver.MaxBytes)}
	var made *C.bigip_driver
	var problem *C.bigip_error
	if C.bigip_driver_cached(inner, &options, &made, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return made, nil
}

func (drivers DriverList) make(authority string) (*C.bigip_driver, error) {
	if len(drivers) == 0 {
		return nil, argumentError("a list of " + authority + " has no driver")
	}
	var args memory
	defer args.release()
	list := unsafe.Slice((**C.bigip_driver)(args.alloc(uintptr(len(drivers))*unsafe.Sizeof((*C.bigip_driver)(nil)))), len(drivers))
	for index, driver := range drivers {
		if driver == nil {
			return nil, argumentError("a driver of " + authority + " is nil")
		}
		made, err := driver.make(authority)
		if err != nil {
			return nil, err
		}
		defer C.bigip_driver_free(made)
		list[index] = made
	}
	var made *C.bigip_driver
	var problem *C.bigip_error
	if C.bigip_driver_list(&list[0], C.size_t(len(list)), &made, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return made, nil
}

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

// milliseconds rounds a part of a millisecond up, so that only zero is zero.
func milliseconds(age time.Duration) C.uint64_t {
	whole := age / time.Millisecond
	if age%time.Millisecond != 0 {
		whole++
	}
	return C.uint64_t(whole)
}

// Names reads the key of each object of a catalogue kind, such as ltm/pool,
// without its settings. A cache can answer.
func (device *Device) Names(ctx context.Context, kind string) ([]Key, error) {
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	args := &memory{}
	name := args.text(kind, "kind")
	found, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_names((*C.bigip_device)(ptr), name, call, (**C.bigip_keys)(unsafe.Pointer(out)), problem)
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

// CacheStatus is what a cache holds now.
type CacheStatus struct {
	// Entries is the number of answers that it keeps, and Bytes their
	// approximate size.
	Entries, Bytes int
	// Hits is the number of answers that it gave, and Misses the number of
	// questions that it asked the device.
	Hits, Misses uint64
	// Writes is the number of writes that run or are in doubt. If there is one,
	// each read goes to the device.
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
