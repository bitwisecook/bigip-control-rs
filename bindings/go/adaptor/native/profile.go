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
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

type profileKind uint8

const (
	noProfile profileKind = iota
	restProfile
	archiveProfile
	fixtureProfile
	fixtureTmshProfile
	orderedProfile
)

// Profile says how an adaptor reaches one authority. Make one with [REST],
// [Archive], [Fixture], [FixtureTmsh] or [Ordered].
type Profile struct {
	kind     profileKind
	driver   Driver
	verifies bool
	name     string
	content  []byte
	fixture  *FixtureDevice
	parts    []Profile
}

// Profiles are the profiles of an adaptor, keyed by authority.
type Profiles map[string]Profile

// REST is iControl REST through your driver. Set verifiesTLS if the driver
// verifies the certificate of the appliance, or the appliance is in this
// process. The library sends a secret only through such a driver, because
// another host could read it.
func REST(driver Driver, verifiesTLS bool) Profile {
	return Profile{kind: restProfile, driver: driver, verifies: verifiesTLS}
}

// Archive is a UCS or an SCF file from bytes. It is read-only.
func Archive(name string, content []byte) Profile {
	return Profile{kind: archiveProfile, name: name, content: slices.Clone(content)}
}

// Fixture is iControl REST of the fixture device, for tests.
func Fixture(device *FixtureDevice) Profile { return Profile{kind: fixtureProfile, fixture: device} }

// FixtureTmsh is tmsh of the fixture device, for tests.
func FixtureTmsh(device *FixtureDevice) Profile {
	return Profile{kind: fixtureTmshProfile, fixture: device}
}

// Ordered reaches one device through more than one driver, in this order,
// such as Ordered(REST(driver, true), FixtureTmsh(lab)). A read uses the next
// driver only when the one before it did not send. A write goes through the
// first driver that carries the whole change. When no driver carries it
// alone, it runs as ordered groups, which need [Transaction.AcceptOrdered].
// When two drivers give a field differently, the first driver wins. A part is
// REST or tmsh: an archive is an error.
func Ordered(parts ...Profile) Profile {
	return Profile{kind: orderedProfile, parts: slices.Clone(parts)}
}

func addProfile(table *C.bigip_profiles, args *memory, authority string, profile Profile) error {
	name := args.text(authority, "authority")
	if args.err != nil {
		return args.err
	}
	var problem *C.bigip_error
	var result C.bigip_result
	switch profile.kind {
	case restProfile:
		if profile.driver == nil {
			return argumentError("the REST profile of " + authority + " has no driver")
		}
		driver, err := newDriver(profile.driver, profile.verifies)
		if err != nil {
			return err
		}
		result = C.bigip_profiles_add_driver(table, name, driver, &problem)
		C.bigip_rest_driver_free(driver)
	case archiveProfile:
		file := args.text(profile.name, "archive name")
		if args.err != nil {
			return args.err
		}
		var content C.bigip_bytes
		if len(profile.content) != 0 {
			block := args.alloc(uintptr(len(profile.content)))
			copy(unsafe.Slice((*byte)(block), len(profile.content)), profile.content)
			content.data, content.length = (*C.uint8_t)(block), C.size_t(len(profile.content))
		}
		result = C.bigip_profiles_add_archive(table, name, file, content, &problem)
	case fixtureProfile:
		if profile.fixture == nil {
			return argumentError("the fixture profile of " + authority + " has no device")
		}
		device, ok := profile.fixture.h.use()
		if !ok {
			return closedError("fixture device")
		}
		result = C.bigip_profiles_add_fixture(table, name, (*C.bigip_fixture_device)(device), &problem)
		profile.fixture.h.done()
	case fixtureTmshProfile, orderedProfile:
		made, err := cProfile(authority, profile)
		if err != nil {
			return err
		}
		result = C.bigip_profiles_add(table, name, made, &problem)
		C.bigip_profile_free(made)
	default:
		return argumentError("the profile of " + authority + " is empty")
	}
	if result != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

// cProfile makes the profile value of the library. The caller frees it.
func cProfile(authority string, profile Profile) (*C.bigip_profile, error) {
	var made *C.bigip_profile
	var problem *C.bigip_error
	var result C.bigip_result
	switch profile.kind {
	case restProfile:
		if profile.driver == nil {
			return nil, argumentError("the REST profile of " + authority + " has no driver")
		}
		driver, err := newDriver(profile.driver, profile.verifies)
		if err != nil {
			return nil, err
		}
		result = C.bigip_profile_driver(driver, &made, &problem)
		C.bigip_rest_driver_free(driver)
	case fixtureProfile, fixtureTmshProfile:
		if profile.fixture == nil {
			return nil, argumentError("the fixture profile of " + authority + " has no device")
		}
		device, ok := profile.fixture.h.use()
		if !ok {
			return nil, closedError("fixture device")
		}
		if profile.kind == fixtureProfile {
			result = C.bigip_profile_fixture((*C.bigip_fixture_device)(device), &made, &problem)
		} else {
			result = C.bigip_profile_fixture_tmsh((*C.bigip_fixture_device)(device), &made, &problem)
		}
		profile.fixture.h.done()
	case orderedProfile:
		parts := make([]*C.bigip_profile, 0, len(profile.parts))
		defer func() {
			for _, part := range parts {
				C.bigip_profile_free(part)
			}
		}()
		for _, part := range profile.parts {
			value, err := cProfile(authority, part)
			if err != nil {
				return nil, err
			}
			parts = append(parts, value)
		}
		// The array holds only pointers of the library, so C can read it.
		var first **C.bigip_profile
		if len(parts) != 0 {
			first = &parts[0]
		}
		result = C.bigip_profile_ordered(first, C.size_t(len(parts)), &made, &problem)
	case archiveProfile:
		// The same refusal as the core gives for a part that is not REST or tmsh.
		return nil, &bigip.Error{Code: "bigip.profile.drivers", Class: bigip.ClassInvalid,
			Message: "the ordered profile of " + authority + " has an archive: a part is REST or tmsh"}
	default:
		return nil, argumentError("the profile of " + authority + " is empty")
	}
	if result != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return made, nil
}
