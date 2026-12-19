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

// Adopt records an ownership claim of each object in the journal, with no
// change to its fields. All claims are written, or none. An object that does
// not exist gives bigip.adopt.absent, an object that changed after
// [Adoption.Expected] gives bigip.adopt.changed, and a claim of another owner
// gives bigip.ownership.other.
func (device *Device) Adopt(ctx context.Context, keys []Key, adoption Adoption) ([]Claim, error) {
	return device.ownership(ctx, keys, adoption, func(ptr *C.bigip_device, keys **C.bigip_key, count C.size_t,
		settings *C.bigip_adoption, out **C.bigip_claims, problem **C.bigip_error,
	) C.bigip_result {
		return C.bigip_device_adopt(ptr, keys, count, settings, out, problem)
	})
}

// Relinquish ends the claims of an owner, and leaves the objects in place. It
// returns the claims that ended. An object without a claim gives
// bigip.ownership.none.
func (device *Device) Relinquish(ctx context.Context, keys []Key, owner, actor, approval string) ([]Claim, error) {
	adoption := Adoption{Owner: owner, Actor: actor, Approval: approval}
	return device.ownership(ctx, keys, adoption, func(ptr *C.bigip_device, keys **C.bigip_key, count C.size_t,
		settings *C.bigip_adoption, out **C.bigip_claims, problem **C.bigip_error,
	) C.bigip_result {
		return C.bigip_device_relinquish(ptr, keys, count, settings, out, problem)
	})
}

// Claims returns the ownership claim of each key, or nil. It reads the journal
// only.
func (device *Device) Claims(keys []Key) ([]*Claim, error) {
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	defer device.h.done()
	var args memory
	defer args.release()
	handles, count := cKeys(ptr, &args, keys)
	if args.err != nil {
		return nil, args.err
	}
	var found *C.bigip_claims
	var problem *C.bigip_error
	if C.bigip_device_claims((*C.bigip_device)(ptr), handles, count, &found, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return claims(found), nil
}

// cKeys makes the keys of the library as an array. The memory frees them.
func cKeys(device unsafe.Pointer, args *memory, keys []Key) (**C.bigip_key, C.size_t) {
	if len(keys) == 0 {
		return nil, 0
	}
	handles := unsafe.Slice((**C.bigip_key)(args.alloc(uintptr(len(keys))*unsafe.Sizeof((*C.bigip_key)(nil)))), len(keys))
	for index, key := range keys {
		handles[index] = cKey(device, args, key)
	}
	return &handles[0], C.size_t(len(keys))
}

func (device *Device) ownership(ctx context.Context, keys []Key, adoption Adoption,
	work func(*C.bigip_device, **C.bigip_key, C.size_t, *C.bigip_adoption, **C.bigip_claims, **C.bigip_error) C.bigip_result,
) ([]Claim, error) {
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	holds := []*handle{device.h}
	args := &memory{}
	settings := (*C.bigip_adoption)(args.alloc(C.sizeof_bigip_adoption))
	settings.owner = args.text(adoption.Owner, "owner")
	settings.managed = args.texts(adoption.Managed, "managed field")
	settings.managed_count = C.size_t(len(adoption.Managed))
	settings.actor = args.text(adoption.Actor, "actor")
	settings.approval = args.text(adoption.Approval, "approval")
	if adoption.Expected != nil {
		retained, _ := adoption.Expected.native.(*libraryView)
		if retained == nil {
			args.fail("the expected view is not a view of a load")
		} else if expected, ok := retained.h.use(); !ok {
			args.fail("the expected view is closed")
		} else {
			holds = append(holds, retained.h)
			settings.expected = (*C.bigip_view)(expected)
		}
	}
	handles, count := cKeys(ptr, args, keys)
	found, err := wait(ctx, holds, args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		settings.call = call
		return work((*C.bigip_device)(ptr), handles, count, settings, (**C.bigip_claims)(unsafe.Pointer(out)), problem)
	})
	runtime.KeepAlive(adoption.Expected)
	if err != nil {
		return nil, err
	}
	made := []Claim{}
	for _, claim := range claims((*C.bigip_claims)(found)) {
		if claim != nil {
			made = append(made, *claim)
		}
	}
	return made, nil
}

// claims copies the claims of a call, nil for a key without one, and frees
// them.
func claims(found *C.bigip_claims) []*Claim {
	defer C.bigip_claims_free(found)
	entries := make([]*Claim, C.bigip_claims_count(found))
	for index := range entries {
		entry := C.bigip_claims_at(found, C.size_t(index))
		if entry == nil {
			continue
		}
		key := C.bigip_claim_key(entry)
		claim := &Claim{
			Authority: goText(C.bigip_claim_authority(entry)),
			Key:       Key{Kind: goText(C.bigip_key_kind(key)), Name: goText(C.bigip_key_name(key))},
			Owner:     goText(C.bigip_claim_owner(entry)),
			Managed:   []string{},
			Digest:    goText(C.bigip_claim_digest(entry)),
			Actor:     goText(C.bigip_claim_actor(entry)),
			Approval:  goText(C.bigip_claim_approval(entry)),
			At:        time.Unix(int64(C.bigip_claim_at(entry)), 0).UTC(),
		}
		for field := range C.bigip_claim_managed_count(entry) {
			claim.Managed = append(claim.Managed, goText(C.bigip_claim_managed_at(entry, field)))
		}
		var revision C.uint64_t
		if C.bigip_claim_revision(entry, &revision) {
			value := uint64(revision)
			claim.Revision = &value
		}
		entries[index] = claim
	}
	return entries
}
