// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include <stdlib.h>
#include "callbacks.h"
*/
import "C"

import (
	"context"
	"errors"
	"runtime"
	"unsafe"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// FixtureMember is a member of the pool of a fixture device.
type FixtureMember struct {
	// Name is the full name, such as /Common/web1:80.
	Name  string
	Ratio int64
}

// FixtureDevice is a device in memory, for tests. Give it to an adaptor with
// a [Fixture] connection, or answer the requests of your own exchange with
// [FixtureDevice.Send].
type FixtureDevice struct{ h *handle }

func newFixture(device *C.bigip_fixture_device) *FixtureDevice {
	made := &FixtureDevice{newHandle(unsafe.Pointer(device), func(p unsafe.Pointer) {
		C.bigip_fixture_device_free((*C.bigip_fixture_device)(p))
	})}
	runtime.SetFinalizer(made, (*FixtureDevice).Close)
	return made
}

// NewFixturePool returns a fixture device with one pool.
func NewFixturePool(pool string, members []FixtureMember) (*FixtureDevice, error) {
	var args memory
	defer args.release()
	name := args.text(pool, "pool")
	var listed *C.bigip_fixture_member
	if len(members) != 0 {
		items := unsafe.Slice((*C.bigip_fixture_member)(args.alloc(uintptr(len(members))*C.sizeof_bigip_fixture_member)), len(members))
		for index, member := range members {
			items[index].name = args.text(member.Name, "member")
			items[index].ratio = C.int64_t(member.Ratio)
		}
		listed = &items[0]
	}
	if args.err != nil {
		return nil, args.err
	}
	var device *C.bigip_fixture_device
	var problem *C.bigip_error
	if C.bigip_fixture_device_pool(name, listed, C.size_t(len(members)), &device, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return newFixture(device), nil
}

// Close frees the fixture device. An adaptor that has it keeps its copy.
func (device *FixtureDevice) Close() error {
	device.h.close()
	return nil
}

// Verified returns a copy of the fixture that verifies its transport, so it
// carries secrets. The copy shares the state of the device.
func (device *FixtureDevice) Verified() (*FixtureDevice, error) {
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("fixture device")
	}
	defer device.h.done()
	made := C.bigip_fixture_device_verified((*C.bigip_fixture_device)(ptr))
	if made == nil {
		return nil, argumentError("the fixture device has no verified copy")
	}
	return newFixture(made), nil
}

// with runs a query on the fixture device. It is false after Close.
func (device *FixtureDevice) with(query func(*C.bigip_fixture_device, *memory) bool) bool {
	ptr, ok := device.h.use()
	if !ok {
		return false
	}
	defer device.h.done()
	var args memory
	defer args.release()
	return query((*C.bigip_fixture_device)(ptr), &args)
}

// AddMonitor adds an HTTP monitor.
func (device *FixtureDevice) AddMonitor(name string, interval int64) error {
	if !device.with(func(ptr *C.bigip_fixture_device, args *memory) bool {
		text := args.text(name, "monitor")
		return args.err == nil && bool(C.bigip_fixture_device_add_monitor(ptr, text, C.int64_t(interval)))
	}) {
		return argumentError("the fixture device refused the monitor " + name)
	}
	return nil
}

// AddPortal adds an access profile, applied, with a policy of two items:
// <profile>_ent with the caption Start, and <profile>_end with Allow. A change
// of an item is an apply cycle, so with another change it makes a switch.
func (device *FixtureDevice) AddPortal(profile string) error {
	if !device.with(func(ptr *C.bigip_fixture_device, args *memory) bool {
		text := args.text(profile, "profile")
		return args.err == nil && bool(C.bigip_fixture_device_add_portal(ptr, text))
	}) {
		return argumentError("the fixture device refused the access profile " + profile)
	}
	return nil
}

// Serve adds a virtual server that uses the profile, so traffic uses it.
func (device *FixtureDevice) Serve(virtualServer, profile string) error {
	if !device.with(func(ptr *C.bigip_fixture_device, args *memory) bool {
		name, text := args.text(virtualServer, "virtual server"), args.text(profile, "profile")
		return args.err == nil && bool(C.bigip_fixture_device_serve(ptr, name, text))
	}) {
		return argumentError("the fixture device refused the virtual server " + virtualServer)
	}
	return nil
}

// VirtualProfiles returns the number of profiles of a virtual server.
func (device *FixtureDevice) VirtualProfiles(virtualServer string) int {
	var count int
	device.with(func(ptr *C.bigip_fixture_device, args *memory) bool {
		name := args.text(virtualServer, "virtual server")
		if args.err != nil {
			return false
		}
		count = int(C.bigip_fixture_device_virtual_profiles(ptr, name))
		return true
	})
	return count
}

// Locks returns the number of lock and token data groups on the device.
func (device *FixtureDevice) Locks() int {
	var locks int
	device.with(func(ptr *C.bigip_fixture_device, _ *memory) bool {
		locks = int(C.bigip_fixture_device_locks(ptr))
		return true
	})
	return locks
}

// Ratio returns the ratio of a member of a pool.
func (device *FixtureDevice) Ratio(pool, member string) (int64, bool) {
	var ratio C.int64_t
	found := device.with(func(ptr *C.bigip_fixture_device, args *memory) bool {
		poolText, memberText := args.text(pool, "pool"), args.text(member, "member")
		return args.err == nil && bool(C.bigip_fixture_device_ratio(ptr, poolText, memberText, &ratio))
	})
	return int64(ratio), found
}

// HasPassword is true once a monitor has a password. The fixture never gives
// the value back.
func (device *FixtureDevice) HasPassword(monitor string) bool {
	return device.with(func(ptr *C.bigip_fixture_device, args *memory) bool {
		text := args.text(monitor, "monitor")
		return args.err == nil && bool(C.bigip_fixture_device_has_password(ptr, text))
	})
}

// Commits returns the number of commits.
func (device *FixtureDevice) Commits() int {
	var commits int
	device.with(func(ptr *C.bigip_fixture_device, _ *memory) bool {
		commits = int(C.bigip_fixture_device_commits(ptr))
		return true
	})
	return commits
}

// Writes returns the number of requests that were not a GET.
func (device *FixtureDevice) Writes() int {
	var writes int
	device.with(func(ptr *C.bigip_fixture_device, _ *memory) bool {
		writes = int(C.bigip_fixture_device_writes(ptr))
		return true
	})
	return writes
}

// Send answers one request that your exchange got from the library, as the
// library made it, so the fixture device is a [transport.Exchange]. A test
// exchange can give each request to it. It works only during the call of the
// exchange.
func (device *FixtureDevice) Send(_ context.Context, request *transport.Request) (*transport.Response, error) {
	found, ok := calls.Load(request)
	if !ok {
		return nil, errors.New("the fixture device answers only a live request of the library")
	}
	call := found.(*liveCall)
	call.lock.Lock()
	defer call.lock.Unlock()
	if !call.live {
		return nil, errors.New("the call of the exchange has ended")
	}
	if call.answered {
		return nil, errors.New("the request has an answer")
	}
	if !device.with(func(ptr *C.bigip_fixture_device, _ *memory) bool {
		return bool(C.bigip_fixture_device_answer(ptr, (*C.bigip_rest_message)(call.message), (*C.bigip_rest_answer)(call.answer)))
	}) {
		return nil, errors.New("the fixture device gave no answer")
	}
	call.answered = true
	return &transport.Response{}, nil
}
