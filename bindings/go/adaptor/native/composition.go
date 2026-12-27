// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"slices"
	"time"
	"unsafe"
)

// ListRule selects how a list routes reads and writes.
type ListRule uint32

const (
	// Ordered falls back on a read only when the previous driver did not send.
	// The first driver that can carry the whole change writes it. If the change
	// uses ordered groups, call [Transaction.AcceptOrdered] before submission.
	Ordered ListRule = C.BIGIP_LIST_ORDERED
)

// ListDriver is an ordered composition for one authority. Its children can be
// leaves, lists or caches.
type ListDriver struct {
	rule     ListRule
	children []Driver
}

// NewListDriver copies the supplied ordering. [OpenDrivers] binds the driver
// and retains the native children. Supply at least one child.
func NewListDriver(rule ListRule, children ...Driver) ListDriver {
	return ListDriver{rule: rule, children: slices.Clone(children)}
}

func (list ListDriver) make(authority string) (*C.bigip_driver, error) {
	if len(list.children) == 0 {
		return nil, argumentError(authority + " has no driver")
	}
	var args memory
	defer args.release()
	children := unsafe.Slice(
		(**C.bigip_driver)(args.alloc(uintptr(len(list.children))*unsafe.Sizeof((*C.bigip_driver)(nil)))),
		len(list.children),
	)
	for index, child := range list.children {
		if child == nil {
			return nil, argumentError("a driver of " + authority + " is nil")
		}
		made, err := child.make(authority)
		if err != nil {
			return nil, err
		}
		children[index] = made
		args.cleanup = append(args.cleanup, func() { C.bigip_driver_free(made) })
	}
	var made *C.bigip_driver
	var problem *C.bigip_error
	if C.bigip_driver_list(&children[0], C.size_t(len(children)), C.bigip_list_rule(list.rule), &made, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return made, nil
}

// CacheOptions sets age and approximate memory limits for a [CachedDriver].
// An age below one millisecond requires fresh evidence. A zero byte limit
// keeps no observations.
type CacheOptions struct {
	MaxAge   time.Duration
	MaxBytes uint
}

// CachedDriver is a configuration cache around one child driver.
type CachedDriver struct {
	child   Driver
	options CacheOptions
}

// NewCachedDriver prepares a driver cache. [Device.LoadKept] must also permit
// the age of an observation. [Device.Load], transaction baselines, qualification,
// readback and recovery use fresh evidence.
func NewCachedDriver(child Driver, options CacheOptions) CachedDriver {
	return CachedDriver{child: child, options: options}
}

func (cached CachedDriver) make(authority string) (*C.bigip_driver, error) {
	if cached.child == nil {
		return nil, argumentError("a cached driver of " + authority + " has no child")
	}
	if cached.options.MaxAge < 0 {
		return nil, argumentError("the cache maximum age must be non-negative")
	}
	child, err := cached.child.make(authority)
	if err != nil {
		return nil, err
	}
	defer C.bigip_driver_free(child)
	options := C.bigip_cache_options{
		max_age_ms: C.uint64_t(cached.options.MaxAge.Milliseconds()),
		max_bytes:  C.size_t(cached.options.MaxBytes),
	}
	var made *C.bigip_driver
	var problem *C.bigip_error
	if C.bigip_driver_cached(child, &options, &made, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return made, nil
}
