// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include <stdlib.h>
#include "front.h"
*/
import "C"

import (
	"context"
	"runtime"
	"slices"
	"sort"
	"time"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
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

// Providers are the journal and the resolver of secrets of an adaptor.
type Providers struct {
	// Journal is the folder of a durable journal. If it is empty, the journal is
	// in memory and ends with the process.
	Journal string
	// Secrets gets the value of a secret. The driver calls it just before the
	// send. secret.SecretResolverFunc makes one from a function.
	Secrets secret.SecretResolver
}

// Adaptor is an open adaptor: the devices of its profiles, and the runs of its
// journal.
type Adaptor struct{ h *handle }

// Open opens an adaptor for the profiles.
func Open(ctx context.Context, profiles Profiles, providers Providers) (*Adaptor, error) {
	table := C.bigip_profiles_new()
	defer C.bigip_profiles_free(table)
	var args memory
	defer args.release()
	authorities := make([]string, 0, len(profiles))
	for authority := range profiles {
		authorities = append(authorities, authority)
	}
	sort.Strings(authorities)
	for _, authority := range authorities {
		if err := addProfile(table, &args, authority, profiles[authority]); err != nil {
			return nil, err
		}
	}
	var held *C.bigip_providers
	var problem *C.bigip_error
	if providers.Journal != "" {
		folder := args.text(providers.Journal, "journal")
		if args.err != nil {
			return nil, args.err
		}
		if C.bigip_providers_journal(folder, &held, &problem) != C.BIGIP_SUCCEEDED {
			return nil, failure(problem)
		}
	} else {
		held = C.bigip_providers_in_memory()
	}
	defer C.bigip_providers_free(held)
	if providers.Secrets != nil {
		resolver, err := newResolver(providers.Secrets)
		if err != nil {
			return nil, err
		}
		set := C.bigip_providers_set_secrets(held, resolver)
		C.bigip_secret_resolver_free(resolver)
		if !set {
			return nil, &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "the providers refused the resolver"}
		}
	}
	found, err := wait(ctx, nil, &memory{}, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_adaptor_open(table, held, call, (**C.bigip_adaptor)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	opened := &Adaptor{newHandle(found, func(p unsafe.Pointer) { C.bigip_adaptor_free((*C.bigip_adaptor)(p)) })}
	runtime.SetFinalizer(opened, (*Adaptor).Close)
	return opened, nil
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

// Close frees the adaptor. A device, a transaction or a run that it gave
// stays usable.
func (adaptor *Adaptor) Close() error {
	adaptor.h.close()
	return nil
}

// Device returns the device of an authority. It does no I/O.
func (adaptor *Adaptor) Device(authority string) (*Device, error) {
	ptr, ok := adaptor.h.use()
	if !ok {
		return nil, closedError("adaptor")
	}
	defer adaptor.h.done()
	var args memory
	defer args.release()
	name := args.text(authority, "authority")
	if args.err != nil {
		return nil, args.err
	}
	var device *C.bigip_device
	var problem *C.bigip_error
	if C.bigip_adaptor_device((*C.bigip_adaptor)(ptr), name, &device, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	opened := &Device{
		h:         newHandle(unsafe.Pointer(device), func(p unsafe.Pointer) { C.bigip_device_free((*C.bigip_device)(p)) }),
		authority: goText(C.bigip_device_authority(device)),
	}
	runtime.SetFinalizer(opened, (*Device).Close)
	return opened, nil
}

// Run finds a run by its ID, from this or another process.
func (adaptor *Adaptor) Run(ctx context.Context, id string) (*Run, error) {
	ptr, ok := adaptor.h.use()
	if !ok {
		return nil, closedError("adaptor")
	}
	args := &memory{}
	text := args.text(id, "run ID")
	found, err := wait(ctx, []*handle{adaptor.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_adaptor_run((*C.bigip_adaptor)(ptr), text, call, (**C.bigip_run)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	return newRun((*C.bigip_run)(found)), nil
}

// Recover continues each run of the journal that has no final outcome, and
// returns their statuses.
func (adaptor *Adaptor) Recover(ctx context.Context) ([]RunStatus, error) {
	ptr, ok := adaptor.h.use()
	if !ok {
		return nil, closedError("adaptor")
	}
	found, err := wait(ctx, []*handle{adaptor.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_adaptor_recover((*C.bigip_adaptor)(ptr), call, (**C.bigip_run_statuses)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	list := (*C.bigip_run_statuses)(found)
	defer C.bigip_run_statuses_free(list)
	statuses := make([]RunStatus, C.bigip_run_statuses_count(list))
	for index := range statuses {
		statuses[index] = runStatus(C.bigip_run_statuses_at(list, C.size_t(index)))
	}
	return statuses, nil
}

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

// field copies a field that the library lends.
func field(source *C.bigip_field) Field {
	if source == nil {
		return Field{State: Unread}
	}
	return Field{Name: goText(source.name), State: FieldState(source.state), Value: value(&source.value)}
}

func observation(source *C.bigip_observation) *Observation {
	key := C.bigip_observation_key(source)
	made := &Observation{
		key:    Key{Kind: goText(C.bigip_key_kind(key)), Name: goText(C.bigip_key_name(key))},
		source: goText(C.bigip_observation_source(source)),
	}
	switch C.bigip_observation_presence(source) {
	case 1:
		made.presence = Present
	case 0:
		made.presence = Absent
	}
	var revision C.uint64_t
	if C.bigip_observation_revision(source, &revision) {
		made.revision, made.hasRevision = uint64(revision), true
	}
	for index := range C.bigip_observation_field_count(source) {
		item := C.bigip_observation_field_at(source, index)
		copied := field(item)
		made.fields = append(made.fields, copied)
		// A field that another driver gave has the name of that driver.
		if driver := goText(C.bigip_observation_field_source(source, item.name)); driver != "" && driver != made.source {
			if made.sources == nil {
				made.sources = map[string]string{}
			}
			made.sources[copied.Name] = driver
		}
	}
	for index := range C.bigip_observation_part_count(source) {
		made.parts = append(made.parts, Part{
			Name:        goText(C.bigip_observation_part_name(source, index)),
			Observation: observation(C.bigip_observation_part_at(source, index)),
		})
	}
	return made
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

// libraryView is the view of the library that a [View] keeps.
type libraryView struct{ h *handle }

func (view *libraryView) release() { view.h.close() }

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

// Transaction is a draft bound to a device and its journal. A transaction has
// one owner: a second call at the same time gets the code
// bigip.transaction.busy.
type Transaction struct {
	h         *handle
	device    *handle
	requestID string
}

// Close frees the transaction. A draft without a submit is discarded; a run
// that was submitted continues.
func (tx *Transaction) Close() error {
	tx.h.close()
	return nil
}

// RequestID returns the request ID.
func (tx *Transaction) RequestID() string { return tx.requestID }

// edit runs one edit. It does no I/O.
func (tx *Transaction) edit(key Key, path []string, work func(*C.bigip_transaction, *C.bigip_key, *memory, **C.char, C.size_t, **C.bigip_error) C.bigip_result) error {
	ptr, ok := tx.h.use()
	if !ok {
		return closedError("transaction")
	}
	defer tx.h.done()
	var args memory
	defer args.release()
	made := cKey(tx.device.pointer(), &args, key)
	names := args.texts(path, "path")
	if args.err != nil {
		return args.err
	}
	var problem *C.bigip_error
	result := work((*C.bigip_transaction)(ptr), made, &args, names, C.size_t(len(path)), &problem)
	if args.err != nil {
		C.bigip_error_free(problem)
		return args.err
	}
	if result != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

// Set sets a field. The path names the field, such as
// {"members", "/Common/web1:80", "ratio"}. A null is not a value: give the
// field back its default with [Transaction.Clear].
func (tx *Transaction) Set(key Key, path []string, value Value) error {
	if value.kind == PendingValue {
		return argumentError("a pending value goes to Transaction.Pending")
	}
	return tx.edit(key, path, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, names **C.char, count C.size_t, problem **C.bigip_error) C.bigip_result {
		data := (*C.bigip_data)(args.alloc(C.sizeof_bigip_data))
		*data = args.data(value)
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_set(ptr, made, names, count, data, problem)
	})
}

// Clear gives a field back its default.
func (tx *Transaction) Clear(key Key, path []string) error {
	return tx.edit(key, path, func(ptr *C.bigip_transaction, made *C.bigip_key, _ *memory, names **C.char, count C.size_t, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_clear(ptr, made, names, count, problem)
	})
}

// Pending marks a field for a value that the source gives later. Qualify
// refuses the transaction until a later edit gives the value.
func (tx *Transaction) Pending(key Key, path []string, source string) error {
	return tx.edit(key, path, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, names **C.char, count C.size_t, problem **C.bigip_error) C.bigip_result {
		text := args.text(source, "source")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_pending(ptr, made, names, count, text, problem)
	})
}

// fieldValues copies the fields of an add or a converge, in name order.
func fieldValues(args *memory, fields map[string]Value) (*C.bigip_field_value, C.size_t) {
	if len(fields) == 0 {
		return nil, 0
	}
	names := make([]string, 0, len(fields))
	for name := range fields {
		names = append(names, name)
	}
	sort.Strings(names)
	values := unsafe.Slice((*C.bigip_field_value)(args.alloc(uintptr(len(names))*C.sizeof_bigip_field_value)), len(names))
	for index, name := range names {
		values[index].name = args.text(name, "field name")
		if field := fields[name]; field.kind == PendingValue {
			values[index].pending = args.text(field.text, "source")
		} else {
			values[index].value = args.data(field)
		}
	}
	return &values[0], C.size_t(len(names))
}

// Add creates an object with these fields. A field can be [Pending].
func (tx *Transaction) Add(key Key, fields map[string]Value) error {
	return tx.edit(key, nil, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, _ **C.char, _ C.size_t, problem **C.bigip_error) C.bigip_result {
		values, count := fieldValues(args, fields)
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_add(ptr, made, values, count, problem)
	})
}

// Delete deletes an object.
func (tx *Transaction) Delete(key Key) error {
	return tx.edit(key, nil, func(ptr *C.bigip_transaction, made *C.bigip_key, _ *memory, _ **C.char, _ C.size_t, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_delete(ptr, made, problem)
	})
}

// Activation sets how the change of an owner that traffic uses, a WAF policy
// or an access profile, goes into effect: "copy" or "in-place". With
// "in-place" the store and the apply run before the switch, and
// [Preview.InPlace] lists the owner. An activation for another kind is the
// blocker bigip.activation.kind.
func (tx *Transaction) Activation(key Key, mode string) error {
	return tx.edit(key, nil, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, _ **C.char, _ C.size_t, problem **C.bigip_error) C.bigip_result {
		text := args.text(mode, "mode")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_activation(ptr, made, text, problem)
	})
}

// Converge makes each managed field have its desired value. A null clears a
// field to a null, and a [Pending] value comes later. A managed field with no
// desired value is cleared, and a field that is not managed does not change. A
// nil managed manages exactly the fields of desired.
func (tx *Transaction) Converge(key Key, desired map[string]Value, managed []string) error {
	return tx.edit(key, nil, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, _ **C.char, _ C.size_t, problem **C.bigip_error) C.bigip_result {
		values, count := fieldValues(args, desired)
		var names **C.char
		if managed != nil {
			names = args.texts(managed, "managed field")
			if names == nil {
				// An empty list manages nothing, and is not NULL.
				names = (**C.char)(args.alloc(unsafe.Sizeof((*C.char)(nil))))
			}
		}
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_converge(ptr, made, values, count, names, C.size_t(len(managed)), problem)
	})
}

// Secret sets a field for a secret to a token. Only the driver gets the value,
// from the resolver of the providers, just before the send, and only through a
// driver that verifies the device.
func (tx *Transaction) Secret(key Key, path []string, token secret.SecretToken) error {
	return tx.edit(key, path, func(ptr *C.bigip_transaction, made *C.bigip_key, args *memory, names **C.char, count C.size_t, problem **C.bigip_error) C.bigip_result {
		held := (*C.bigip_secret_token)(args.alloc(C.sizeof_bigip_secret_token))
		held.secret = args.text(token.Secret, "secret")
		held.source = args.optional(token.Source, "source")
		held.version = args.optional(token.Version, "version")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_transaction_secret(ptr, made, names, count, held, problem)
	})
}

// Stored returns the stored form of the preview, as JSON with no secret.
// [Device.Restore] makes a transaction from it again.
func (tx *Transaction) Stored() ([]byte, error) {
	ptr, ok := tx.h.use()
	if !ok {
		return nil, closedError("transaction")
	}
	defer tx.h.done()
	var stored *C.char
	var problem *C.bigip_error
	if C.bigip_transaction_stored((*C.bigip_transaction)(ptr), &stored, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	defer C.bigip_text_free(stored)
	return []byte(C.GoString(stored)), nil
}

// Preview returns the pure preview. It does no I/O.
func (tx *Transaction) Preview() (*Preview, error) {
	ptr, ok := tx.h.use()
	if !ok {
		return nil, closedError("transaction")
	}
	defer tx.h.done()
	var made *C.bigip_preview
	var problem *C.bigip_error
	if C.bigip_transaction_preview((*C.bigip_transaction)(ptr), &made, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return preview(made), nil
}

// Check returns every reason why the end result of the edits is not valid. It
// does no I/O.
func (tx *Transaction) Check() ([]error, error) {
	ptr, ok := tx.h.use()
	if !ok {
		return nil, closedError("transaction")
	}
	defer tx.h.done()
	var list *C.bigip_errors
	var problem *C.bigip_error
	if C.bigip_transaction_check((*C.bigip_transaction)(ptr), &list, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	defer C.bigip_errors_free(list)
	problems := make([]error, C.bigip_errors_count(list))
	for index := range problems {
		problems[index] = lent(C.bigip_errors_at(list, C.size_t(index)))
	}
	return problems, nil
}

// AcceptIrreversible accepts the steps that have no inverse, which
// [Preview.Irreversible] lists. Without it, Submit and Commit refuse them with
// the code bigip.qualify.irreversible.
func (tx *Transaction) AcceptIrreversible() error {
	return tx.setting(func(ptr *C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_accept_irreversible(ptr, problem)
	})
}

// AcceptOrdered accepts an ordered plan: a change that no single driver of an
// [Ordered] profile carries runs as the groups that [Preview.Groups] lists,
// each in its own native transaction, not as one switch. Without it, Submit,
// Commit and Prepare refuse such a plan with the code bigip.plan.ordered.
func (tx *Transaction) AcceptOrdered() error {
	return tx.setting(func(ptr *C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_accept_ordered(ptr, problem)
	})
}

// ForbidIrreversible refuses each step that has no inverse, also after an
// accept, with the code bigip.call.irreversible.
func (tx *Transaction) ForbidIrreversible() error {
	return tx.setting(func(ptr *C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_forbid_irreversible(ptr, problem)
	})
}

func (tx *Transaction) setting(work func(*C.bigip_transaction, **C.bigip_error) C.bigip_result) error {
	ptr, ok := tx.h.use()
	if !ok {
		return closedError("transaction")
	}
	defer tx.h.done()
	var problem *C.bigip_error
	if work((*C.bigip_transaction)(ptr), &problem) != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

// lent returns the error for a C error that another object lends.
func lent(problem *C.bigip_error) error {
	return wire.Failure([]byte(C.GoString(C.bigip_error_record(problem))))
}

// wait runs one wait on the transaction.
func (tx *Transaction) wait(ctx context.Context,
	work func(ptr *C.bigip_transaction, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result,
) (unsafe.Pointer, error) {
	ptr, ok := tx.h.use()
	if !ok {
		return nil, closedError("transaction")
	}
	return wait(ctx, []*handle{tx.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return work((*C.bigip_transaction)(ptr), call, out, problem)
		})
}

// Load reads the baseline of each object that the edits name.
func (tx *Transaction) Load(ctx context.Context) error {
	_, err := tx.wait(ctx, func(ptr *C.bigip_transaction, call *C.bigip_call, _ *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_load(ptr, call, problem)
	})
	return err
}

// Qualify reads the footprint again and checks it. It has no effect.
func (tx *Transaction) Qualify(ctx context.Context) (*Preview, error) {
	found, err := tx.wait(ctx,
		func(ptr *C.bigip_transaction, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_transaction_qualify(ptr, call, (**C.bigip_preview)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	return preview((*C.bigip_preview)(found)), nil
}

// Submit qualifies, admits with the request ID, and returns the run without a
// wait for its outcome.
func (tx *Transaction) Submit(ctx context.Context) (*Run, error) {
	found, err := tx.wait(ctx, func(ptr *C.bigip_transaction, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_submit(ptr, call, (**C.bigip_run)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return newRun((*C.bigip_run)(found)), nil
}

// Commit submits, then waits for the outcome.
func (tx *Transaction) Commit(ctx context.Context) (*Outcome, error) {
	found, err := tx.wait(ctx, func(ptr *C.bigip_transaction, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_commit(ptr, call, (**C.bigip_outcome)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return newOutcome((*C.bigip_outcome)(found)), nil
}

// Prepare locks, runs each step before the switch, and stops before it. The
// [Prepared] handle renews the locks until [Prepared.Commit],
// [Prepared.Stop], its Close or the hold limit.
func (tx *Transaction) Prepare(ctx context.Context) (*Prepared, error) {
	found, err := tx.wait(ctx, func(ptr *C.bigip_transaction, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_prepare(ptr, call, (**C.bigip_prepared)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return newPrepared((*C.bigip_prepared)(found)), nil
}

// SetOwner makes the transaction change objects for an owner. A claim of
// another owner is a blocker. Without an owner, the transaction changes only
// objects that have no claim. It does no I/O.
func (tx *Transaction) SetOwner(owner string) error {
	var args memory
	defer args.release()
	text := args.text(owner, "owner")
	if args.err != nil {
		return args.err
	}
	return tx.setting(func(ptr *C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_set_owner(ptr, text, problem)
	})
}

// SetHoldLimit sets how long a prepared transaction waits for the program
// before it aborts. The library counts whole seconds, so a part of a second
// counts as one second. A negative limit is an error.
func (tx *Transaction) SetHoldLimit(limit time.Duration) error {
	if limit < 0 {
		return argumentError("a hold limit is not negative")
	}
	seconds := uint64(limit / time.Second)
	if limit%time.Second != 0 {
		seconds++
	}
	return tx.setting(func(ptr *C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		return C.bigip_transaction_set_hold_limit(ptr, C.uint64_t(seconds), problem)
	})
}

// Run returns the run, from admission. It is false before admission.
func (tx *Transaction) Run() (*Run, bool) {
	ptr, ok := tx.h.use()
	if !ok {
		return nil, false
	}
	defer tx.h.done()
	var run *C.bigip_run
	if !C.bigip_transaction_run((*C.bigip_transaction)(ptr), &run) || run == nil {
		return nil, false
	}
	return newRun(run), true
}

func preview(made *C.bigip_preview) *Preview {
	defer C.bigip_preview_free(made)
	copied := &Preview{
		digest: goText(C.bigip_preview_digest(made)),
		ready:  bool(C.bigip_preview_ready(made)),
		json:   []byte(goText(C.bigip_preview_json(made))),
	}
	for index := range C.bigip_preview_change_count(made) {
		change := C.bigip_preview_change_at(made, index)
		var path []string
		if change.path_count != 0 {
			for _, name := range unsafe.Slice(change.path, int(change.path_count)) {
				path = append(path, goText(name))
			}
		}
		copied.changes = append(copied.changes, Change{
			Key:            Key{Kind: goText(change.kind), Name: goText(change.name)},
			Path:           path,
			Classification: goText(change.classification),
			Before:         value(&change.before),
			Operation:      goText(change.operation),
			Value:          value(&change.value),
		})
	}
	for index := range C.bigip_preview_blocker_count(made) {
		copied.blockers = append(copied.blockers, lent(C.bigip_preview_blocker_at(made, index)))
	}
	for index := range C.bigip_preview_irreversible_count(made) {
		copied.irreversible = append(copied.irreversible, lent(C.bigip_preview_irreversible_at(made, index)))
	}
	for index := range C.bigip_preview_in_place_count(made) {
		copied.inPlace = append(copied.inPlace, lent(C.bigip_preview_in_place_at(made, index)))
	}
	for index := range C.bigip_preview_group_count(made) {
		group := Group{Driver: goText(C.bigip_preview_group_driver(made, index))}
		for at := range C.bigip_preview_group_key_count(made, index) {
			key := C.bigip_preview_group_key_at(made, index, at)
			group.Keys = append(group.Keys, Key{Kind: goText(C.bigip_key_kind(key)), Name: goText(C.bigip_key_name(key))})
		}
		copied.groups = append(copied.groups, group)
	}
	return copied
}

// Run is a durable run. Close frees the handle; the run continues.
type Run struct {
	h  *handle
	id string
}

func freeRun(p unsafe.Pointer) { C.bigip_run_free((*C.bigip_run)(p)) }

func newRun(run *C.bigip_run) *Run {
	made := &Run{h: newHandle(unsafe.Pointer(run), freeRun), id: goText(C.bigip_run_id(run))}
	runtime.SetFinalizer(made, (*Run).Close)
	return made
}

// Close frees the handle. The run continues.
func (run *Run) Close() error {
	run.h.close()
	return nil
}

// ID returns the run ID. [Adaptor.Run] finds the run by it, also from another
// process.
func (run *Run) ID() string { return run.id }

func (run *Run) wait(ctx context.Context,
	work func(ptr *C.bigip_run, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result,
) (unsafe.Pointer, error) {
	ptr, ok := run.h.use()
	if !ok {
		return nil, closedError("run")
	}
	return wait(ctx, []*handle{run.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return work((*C.bigip_run)(ptr), call, out, problem)
		})
}

func freeStatus(p unsafe.Pointer) { C.bigip_run_status_free((*C.bigip_run_status)(p)) }

func runStatus(status *C.bigip_run_status) RunStatus {
	return RunStatus{
		ID:       goText(C.bigip_run_status_id(status)),
		State:    goText(C.bigip_run_status_state(status)),
		Attempts: uint32(C.bigip_run_status_attempts(status)),
	}
}

func ownedStatus(found unsafe.Pointer) RunStatus {
	defer freeStatus(found)
	return runStatus((*C.bigip_run_status)(found))
}

// Status returns the status. It reads only the journal.
func (run *Run) Status(ctx context.Context) (RunStatus, error) {
	found, err := run.wait(ctx, func(ptr *C.bigip_run, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_run_status_of(ptr, call, (**C.bigip_run_status)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return RunStatus{}, err
	}
	return ownedStatus(found), nil
}

// Outcome continues the run until it has an outcome or is in doubt. The end
// of the context ends the wait only.
func (run *Run) Outcome(ctx context.Context) (*Outcome, error) {
	found, err := run.wait(ctx, func(ptr *C.bigip_run, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_run_outcome(ptr, call, (**C.bigip_outcome)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return newOutcome((*C.bigip_outcome)(found)), nil
}

// Stop asks the core to stop the run at the next safe point.
func (run *Run) Stop(ctx context.Context) (RunStatus, error) {
	found, err := run.wait(ctx, func(ptr *C.bigip_run, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_run_stop(ptr, call, (**C.bigip_run_status)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return RunStatus{}, err
	}
	return ownedStatus(found), nil
}

// Prepared is a transaction that ran each step before its switch, and holds
// its locks. [Prepared.Commit] or [Prepared.Stop] uses it up: a second use
// gives the code bigip.prepare.done. Close without a commit or a stop lets the
// locks expire, and the hold limit aborts the run.
type Prepared struct{ h *handle }

func freePrepared(p unsafe.Pointer) { C.bigip_prepared_free((*C.bigip_prepared)(p)) }

func newPrepared(prepared *C.bigip_prepared) *Prepared {
	made := &Prepared{h: newHandle(unsafe.Pointer(prepared), freePrepared)}
	runtime.SetFinalizer(made, (*Prepared).Close)
	return made
}

// Close frees the handle. It does not stop the run.
func (prepared *Prepared) Close() error {
	prepared.h.close()
	return nil
}

// Run returns the run, or nil after Close.
func (prepared *Prepared) Run() *Run {
	ptr, ok := prepared.h.use()
	if !ok {
		return nil
	}
	defer prepared.h.done()
	var run *C.bigip_run
	if !C.bigip_prepared_run((*C.bigip_prepared)(ptr), &run) || run == nil {
		return nil
	}
	return newRun(run)
}

// Preview returns the qualified preview that the run prepared, or nil after
// Close.
func (prepared *Prepared) Preview() *Preview {
	ptr, ok := prepared.h.use()
	if !ok {
		return nil
	}
	defer prepared.h.done()
	var made *C.bigip_preview
	if !C.bigip_prepared_preview((*C.bigip_prepared)(ptr), &made) || made == nil {
		return nil
	}
	return preview(made)
}

func (prepared *Prepared) wait(ctx context.Context,
	work func(ptr *C.bigip_prepared, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result,
) (unsafe.Pointer, error) {
	ptr, ok := prepared.h.use()
	if !ok {
		return nil, closedError("prepared transaction")
	}
	return wait(ctx, []*handle{prepared.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return work((*C.bigip_prepared)(ptr), call, out, problem)
		})
}

// Commit sends the switch, then waits for the outcome. The end of the context
// ends the wait only.
func (prepared *Prepared) Commit(ctx context.Context) (*Outcome, error) {
	found, err := prepared.wait(ctx, func(ptr *C.bigip_prepared, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_prepared_commit(ptr, call, (**C.bigip_outcome)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return newOutcome((*C.bigip_outcome)(found)), nil
}

// Stop aborts before the switch, and gives up the locks.
func (prepared *Prepared) Stop(ctx context.Context) (RunStatus, error) {
	found, err := prepared.wait(ctx, func(ptr *C.bigip_prepared, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_prepared_stop(ptr, call, (**C.bigip_run_status)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return RunStatus{}, err
	}
	return ownedStatus(found), nil
}

// Outcome is the outcome of a run.
type Outcome struct{ h *handle }

func freeOutcome(p unsafe.Pointer) { C.bigip_outcome_free((*C.bigip_outcome)(p)) }

func newOutcome(outcome *C.bigip_outcome) *Outcome {
	made := &Outcome{h: newHandle(unsafe.Pointer(outcome), freeOutcome)}
	runtime.SetFinalizer(made, (*Outcome).Close)
	return made
}

// Close frees the outcome.
func (outcome *Outcome) Close() error {
	outcome.h.close()
	return nil
}

// Committed is true when the run committed. It is false when the device
// already had the values, so the run owns nothing.
func (outcome *Outcome) Committed() bool {
	ptr, ok := outcome.h.use()
	if !ok {
		return false
	}
	defer outcome.h.done()
	return bool(C.bigip_outcome_committed((*C.bigip_outcome)(ptr)))
}

// Attempt returns the attempt that committed, or empty text.
func (outcome *Outcome) Attempt() string {
	ptr, ok := outcome.h.use()
	if !ok {
		return ""
	}
	defer outcome.h.done()
	return goText(C.bigip_outcome_attempt((*C.bigip_outcome)(ptr)))
}

// Run returns the run of the outcome, or nil after Close.
func (outcome *Outcome) Run() *Run {
	ptr, ok := outcome.h.use()
	if !ok {
		return nil
	}
	defer outcome.h.done()
	var run *C.bigip_run
	if !C.bigip_outcome_run((*C.bigip_outcome)(ptr), &run) || run == nil {
		return nil
	}
	return newRun(run)
}

// AcceptIrreversible accepts the steps of the revert that have no inverse. It
// does nothing after Close.
func (outcome *Outcome) AcceptIrreversible() {
	ptr, ok := outcome.h.use()
	if !ok {
		return
	}
	defer outcome.h.done()
	C.bigip_outcome_accept_irreversible((*C.bigip_outcome)(ptr))
}

// AcceptOrdered accepts a revert that runs as ordered groups. It does nothing
// after Close.
func (outcome *Outcome) AcceptOrdered() {
	ptr, ok := outcome.h.use()
	if !ok {
		return
	}
	defer outcome.h.done()
	C.bigip_outcome_accept_ordered((*C.bigip_outcome)(ptr))
}

// ForbidIrreversible refuses each step of the revert that has no inverse, also
// after an accept. It does nothing after Close.
func (outcome *Outcome) ForbidIrreversible() {
	ptr, ok := outcome.h.use()
	if !ok {
		return
	}
	defer outcome.h.done()
	C.bigip_outcome_forbid_irreversible((*C.bigip_outcome)(ptr))
}

// Revert makes a new transaction that restores the values before the run, and
// returns its outcome. A run that wrote a secret cannot go back: the error has
// the code bigip.revert.irreversible. A revert step without an inverse needs
// [Outcome.AcceptIrreversible].
func (outcome *Outcome) Revert(ctx context.Context) (*Outcome, error) {
	ptr, ok := outcome.h.use()
	if !ok {
		return nil, closedError("outcome")
	}
	found, err := wait(ctx, []*handle{outcome.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_outcome_revert((*C.bigip_outcome)(ptr), call, (**C.bigip_outcome)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	return newOutcome((*C.bigip_outcome)(found)), nil
}
