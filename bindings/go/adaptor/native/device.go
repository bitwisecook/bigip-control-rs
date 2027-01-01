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
	"encoding/json"
	"runtime"
	"time"
	"unsafe"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

// Device addresses one authority. Use [Adaptor.Device] to select it without a
// read, then [Device.Load] to read objects. Use [Device.Key] to make a key
// without contacting the source. Call [Device.Close] when you finish.
//
// # Read a saved listener and follow its default pool
//
// Use a Device opened with an [ArchiveDriver]. The load reads the saved
// configuration. Later lookups use that view and do not read the file again.
//
//	view, err := device.Load(ctx, native.LoadOptions{
//		Kinds:  []string{objects.KindLTMVirtual},
//		Follow: []string{"default-pool.monitor", "rules"},
//	})
//	if err != nil {
//		return err
//	}
//	defer view.Close()
//
// Run the [complete archive fixture] as shown in the [Go manual]. Its saved SCF
// gives listener destination 2001:db8::10%0.443 and pool /Tenant/App/backend.
// See the [read-to-view diagram] for the path from the source to the view.
//
// [complete archive fixture]: https://bitwisecook.github.io/bigip-control-rs/bindings/go/examples/adaptor/archive/main.go
// [Go manual]: https://bitwisecook.github.io/bigip-control-rs/bindings/go/docs/getting-started.html#read-a-saved-listener-and-tls-association
// [read-to-view diagram]: https://bitwisecook.github.io/bigip-control-rs/docs/design/object-model.html#observation-flow-diagram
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
	if _, ok := device.h.use(); !ok {
		return Key{}, closedError("device")
	}
	defer device.h.done()
	var args memory
	defer args.release()
	key := cKey(&args, Key{Kind: kind, Name: path})
	if args.err != nil {
		return Key{}, args.err
	}
	return goKey(key), nil
}

// goKey copies a key that the library lends.
func goKey(source *C.bigip_key) Key {
	key := Key{Kind: goText(C.bigip_key_kind(source)), Name: goText(C.bigip_key_name(source))}
	if parent := C.bigip_key_parent(source); parent != nil {
		key.owner = goKey(parent)
	}
	return key
}

// cKey makes the key of the library. The memory frees it. A failure is the
// error of the memory.
func cKey(args *memory, key Key) *C.bigip_key {
	var owner *C.bigip_key
	parent, part := key.Parent()
	if part {
		owner = cKey(args, parent)
	}
	kind, name := args.text(key.Kind, "kind"), args.text(key.Name, "name")
	if args.err != nil {
		return nil
	}
	var made *C.bigip_key
	var problem *C.bigip_error
	result := C.bigip_result(C.BIGIP_SUCCEEDED)
	if part {
		result = C.bigip_key_part(owner, kind, name, &made, &problem)
	} else {
		result = C.bigip_key_new(kind, name, &made, &problem)
	}
	if result != C.BIGIP_SUCCEEDED {
		args.err = failure(problem)
		return nil
	}
	args.cleanup = append(args.cleanup, func() { C.bigip_key_free(made) })
	return made
}

// Load requests fresh evidence from the configured source and returns a [View]
// from that read. It does not change configuration. [LoadOptions] selects
// kinds, keys and link paths. Keep the view open while you follow links, then
// call [View.Close].
//
// A deadline or cancellation in ctx can end the wait with a [WaitError]. Its
// [WaitError.Unwrap] gives the context error. A failed load returns no view.
// With a partial load, [View.Refused] gives errors for refused kinds.
//
// [View.Get] reports false if the view has no entry for the key. If it has an
// entry, [Observation.Presence] distinguishes Present, Absent and
// PresenceUnknown. A saved file can omit fields. [Observation.Field] reports
// false when the source did not give that field.
func (device *Device) Load(ctx context.Context, options LoadOptions) (*View, error) {
	return device.load(ctx, options, 0)
}

// LoadKept loads the same scope as [Device.Load]. It allows observations younger
// than maxAge and the driver's cache limit. A maximum age below one millisecond
// requests fresh evidence. An earlier observation can be useful for display.
// Transaction baselines, qualification and readback use fresh evidence.
func (device *Device) LoadKept(ctx context.Context, options LoadOptions, maxAge time.Duration) (*View, error) {
	if maxAge < 0 {
		return nil, argumentError("the maximum observation age must be non-negative")
	}
	return device.load(ctx, options, C.uint64_t(maxAge.Milliseconds()))
}

func (device *Device) load(ctx context.Context, options LoadOptions, maxAge C.uint64_t) (*View, error) {
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	args := &memory{}
	settings := loadSettings(args, options)
	found, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			settings.call = call
			return C.bigip_device_load_kept((*C.bigip_device)(ptr), settings, maxAge, (**C.bigip_view)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	return newView((*C.bigip_view)(found)), nil
}

// loadSettings copies the options of a load.
func loadSettings(args *memory, options LoadOptions) *C.bigip_load_options {
	settings := (*C.bigip_load_options)(args.alloc(C.sizeof_bigip_load_options))
	settings.kinds, settings.kind_count = args.texts(options.Kinds, "kind"), C.size_t(len(options.Kinds))
	settings.partial = C.bool(options.Partial)
	settings.whole = C.bool(options.Whole)
	if len(options.Keys) != 0 {
		keys := unsafe.Slice((**C.bigip_key)(args.alloc(uintptr(len(options.Keys))*unsafe.Sizeof((*C.bigip_key)(nil)))), len(options.Keys))
		for index, key := range options.Keys {
			keys[index] = cKey(args, key)
		}
		settings.keys, settings.key_count = &keys[0], C.size_t(len(keys))
	}
	settings.follow, settings.follow_count = args.texts(options.Follow, "follow path"), C.size_t(len(options.Follow))
	return settings
}

// newView copies a view, and takes it.
func newView(loaded *C.bigip_view) *View {
	// The view keeps the view of the library for an adoption that names it.
	view := &View{authority: goText(C.bigip_view_authority(loaded))}
	free := func(p unsafe.Pointer) { C.bigip_view_free((*C.bigip_view)(p)) }
	view.native = &libraryView{newHandle(unsafe.Pointer(loaded), free)}
	runtime.SetFinalizer(view, (*View).Close)
	for index := range C.bigip_view_count(loaded) {
		view.observations = append(view.observations, observation(C.bigip_view_at(loaded, index), true))
	}
	// The library gives one entry for each other driver of a field, in order.
	for index := range C.bigip_view_difference_count(loaded) {
		entry := C.bigip_view_difference_at(loaded, index)
		key := goKey(entry.key)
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
	for index := range C.bigip_view_refused_count(loaded) {
		if view.refused == nil {
			view.refused = map[string]error{}
		}
		kind := goText(C.bigip_view_refused_at(loaded, index))
		view.refused[kind] = view.KindError(kind)
	}
	return view
}

// Statistics reads one statistics kind against a loaded view of this device.
func (device *Device) Statistics(ctx context.Context, view *View, kind string) (*Statistics, error) {
	if view == nil {
		return nil, argumentError("missing statistics view")
	}
	native, ok := view.native.(*libraryView)
	if !ok {
		return nil, closedError("view")
	}
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	loaded, ok := native.h.use()
	if !ok {
		device.h.done()
		return nil, closedError("view")
	}
	args := &memory{}
	name := args.text(kind, "statistics kind")
	result, err := wait(ctx, []*handle{device.h, native.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_statistics((*C.bigip_device)(ptr), (*C.bigip_view)(loaded),
				name, call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	raw := (*C.char)(result)
	defer C.bigip_text_free(raw)
	stats := &Statistics{View: view}
	if err := json.Unmarshal([]byte(goText(raw)), stats); err != nil {
		return nil, err
	}
	return stats, nil
}

// DeviceIdentity is the version and the build of a device.
type DeviceIdentity struct {
	Version string `json:"version"`
	Build   string `json:"build"`
}

// Identity reads the version and the build of the device. It is one small read,
// so it also shows if the device answers. An archive gives an error of the class
// unsupported.
func (device *Device) Identity(ctx context.Context) (DeviceIdentity, error) {
	var identity DeviceIdentity
	err := device.report(ctx, &identity, func(ptr *C.bigip_device, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
		return C.bigip_device_identity(ptr, call, out, problem)
	})
	return identity, err
}

// Access is what the account of the first connection of a device can see.
type Access struct {
	Account string `json:"account"`
	// Shell is bash, tmsh or none.
	Shell string `json:"shell"`
	// Roles is the role in each partition. The partition all-partitions is
	// every partition.
	Roles             map[string]string `json:"roles"`
	SeesAllPartitions bool              `json:"sees_all_partitions"`
}

// Access reads what the account can see. It is nil for a device without an
// account, such as an archive.
func (device *Device) Access(ctx context.Context) (*Access, error) {
	var access *Access
	err := device.report(ctx, &access, func(ptr *C.bigip_device, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
		return C.bigip_device_access(ptr, call, out, problem)
	})
	return access, err
}

// report runs a read of the device that gives JSON.
func (device *Device) report(ctx context.Context, into any,
	work func(*C.bigip_device, *C.bigip_call, **C.char, **C.bigip_error) C.bigip_result) error {
	ptr, ok := device.h.use()
	if !ok {
		return closedError("device")
	}
	result, err := wait(ctx, []*handle{device.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return work((*C.bigip_device)(ptr), call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return err
	}
	raw := (*C.char)(result)
	defer C.bigip_text_free(raw)
	return json.Unmarshal([]byte(goText(raw)), into)
}

// FirstContact describes the result of a bootstrap login probe.
type FirstContact struct {
	State      string `json:"state"`
	HTTPStatus uint16 `json:"http_status"`
}

// FirstContact probes the REST driver's configured account with a password token.
func (device *Device) FirstContact(ctx context.Context, current secret.SecretToken) (FirstContact, error) {
	var report FirstContact
	ptr, ok := device.h.use()
	if !ok {
		return report, closedError("device")
	}
	args := &memory{}
	token := args.secretToken(current)
	result, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_first_contact((*C.bigip_device)(ptr), token, call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return report, err
	}
	raw := (*C.char)(result)
	defer C.bigip_text_free(raw)
	if err := json.Unmarshal([]byte(goText(raw)), &report); err != nil {
		return FirstContact{}, err
	}
	return report, nil
}

// BaselineReadiness describes whether the device can process local operations.
// A nil field means the device supplied no evidence for it.
type BaselineReadiness struct {
	MCPPhase           *string `json:"mcp_phase"`
	Config             *bool   `json:"config"`
	License            *bool   `json:"license"`
	Provision          *bool   `json:"provision"`
	ConfigurationReady bool    `json:"configuration_ready"`
}

// BaselineReadiness reads the device's local MCP and readiness flags.
func (device *Device) BaselineReadiness(ctx context.Context) (BaselineReadiness, error) {
	var report BaselineReadiness
	ptr, ok := device.h.use()
	if !ok {
		return report, closedError("device")
	}
	result, err := wait(ctx, []*handle{device.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_baseline_readiness((*C.bigip_device)(ptr), call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return report, err
	}
	raw := (*C.char)(result)
	defer C.bigip_text_free(raw)
	if err := json.Unmarshal([]byte(goText(raw)), &report); err != nil {
		return BaselineReadiness{}, err
	}
	return report, nil
}

// LicenseStatus holds the selected fields that the device reported. Dates use
// the device's format. A nil field means the device supplied no evidence.
type LicenseStatus struct {
	LicensedVersion  *string `json:"licensed_version"`
	PlatformID       *string `json:"platform_id"`
	LicenseEndDate   *string `json:"license_end_date"`
	ServiceCheckDate *string `json:"service_check_date"`
}

// LicenseStatus reads the device's running licence report.
func (device *Device) LicenseStatus(ctx context.Context) (LicenseStatus, error) {
	var report LicenseStatus
	ptr, ok := device.h.use()
	if !ok {
		return report, closedError("device")
	}
	result, err := wait(ctx, []*handle{device.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_license_status((*C.bigip_device)(ptr), call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return report, err
	}
	raw := (*C.char)(result)
	defer C.bigip_text_free(raw)
	if err := json.Unmarshal([]byte(goText(raw)), &report); err != nil {
		return LicenseStatus{}, err
	}
	return report, nil
}

// ConfigSyncRevision is the full ConfigSync commit identifier.
type ConfigSyncRevision struct {
	Originator   string `json:"originator"`
	ID           uint64 `json:"id"`
	DeviceDataID uint64 `json:"device_data_id"`
	Timestamp    uint64 `json:"timestamp"`
}

// ConfigSyncGroup contains this endpoint's view of a group. A nil
// member revision represents an uninitialised commit.
type ConfigSyncGroup struct {
	Group          string                         `json:"group"`
	Local          string                         `json:"local"`
	AutoSync       *bool                          `json:"auto_sync"`
	FullLoadOnSync *bool                          `json:"full_load_on_sync"`
	Kind           *string                        `json:"kind"`
	Members        map[string]*ConfigSyncRevision `json:"members"`
}

// ConfigSyncGroup reads the running revision evidence from a protected tmsh carrier.
func (device *Device) ConfigSyncGroup(ctx context.Context, group string) (ConfigSyncGroup, error) {
	var report ConfigSyncGroup
	ptr, ok := device.h.use()
	if !ok {
		return report, closedError("device")
	}
	args := &memory{}
	name := args.text(group, "ConfigSync group")
	result, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_config_sync_group((*C.bigip_device)(ptr), name, call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return report, err
	}
	raw := (*C.char)(result)
	defer C.bigip_text_free(raw)
	if err := json.Unmarshal([]byte(goText(raw)), &report); err != nil {
		return ConfigSyncGroup{}, err
	}
	return report, nil
}

// NetworkSettings is the selected management singleton and its observed
// lists. A nil list means the device did not supply the field.
type NetworkSettings struct {
	Service     string   `json:"service"`
	NameServers []string `json:"name_servers"`
	Search      []string `json:"search"`
	Servers     []string `json:"servers"`
}

// NetworkSettings reads management DNS or NTP through tmsh.
func (device *Device) NetworkSettings(ctx context.Context, service string) (NetworkSettings, error) {
	var report NetworkSettings
	ptr, ok := device.h.use()
	if !ok {
		return report, closedError("device")
	}
	args := &memory{}
	name := args.text(service, "network service")
	result, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_network_settings((*C.bigip_device)(ptr), name, call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return report, err
	}
	raw := (*C.char)(result)
	defer C.bigip_text_free(raw)
	if err := json.Unmarshal([]byte(goText(raw)), &report); err != nil {
		return NetworkSettings{}, err
	}
	return report, nil
}

// NetworkBaseline drafts list replacements for a management singleton.
// Use settings JSON with service "dns" and name_servers or search, or service
// "ntp" and servers. An omitted list stays unmanaged. No I/O.
func (device *Device) NetworkBaseline(settings []byte, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		document := args.text(string(settings), "management network settings")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_network_baseline(ptr, document, id, made, problem)
	})
}

// SoftwareRelease is the product, version and build reported by the device.
type SoftwareRelease struct {
	Product string `json:"product"`
	Version string `json:"version"`
	Build   string `json:"build"`
}

// SoftwareImage describes a staged ISO.
type SoftwareImage struct {
	Name     string           `json:"name"`
	Release  *SoftwareRelease `json:"release"`
	Verified *bool            `json:"verified"`
}

// SoftwareVolume is a boot location and its last installation status.
type SoftwareVolume struct {
	Name    string           `json:"name"`
	Active  *bool            `json:"active"`
	Release *SoftwareRelease `json:"release"`
	Empty   bool             `json:"empty"`
	Status  *string          `json:"status"`
}

// SoftwareInventory reports staged images and boot volumes through tmsh.
type SoftwareInventory struct {
	Images  []SoftwareImage  `json:"images"`
	Volumes []SoftwareVolume `json:"volumes"`
}

// SoftwareInventory reads staged images and boot-volume status through tmsh.
func (device *Device) SoftwareInventory(ctx context.Context) (SoftwareInventory, error) {
	var report SoftwareInventory
	ptr, ok := device.h.use()
	if !ok {
		return report, closedError("device")
	}
	result, err := wait(ctx, []*handle{device.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_software_inventory((*C.bigip_device)(ptr), call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return report, err
	}
	raw := (*C.char)(result)
	defer C.bigip_text_free(raw)
	if err := json.Unmarshal([]byte(goText(raw)), &report); err != nil {
		return SoftwareInventory{}, err
	}
	return report, nil
}

// SoftwareInstall drafts an install of a staged ISO on an inactive volume.
// The request does no I/O until the transaction reads its baseline.
func (device *Device) SoftwareInstall(image, sha256, volume, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		file := args.text(image, "software image")
		digest := args.text(sha256, "software image SHA-256")
		target := args.text(volume, "boot volume")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_software_install(ptr, file, digest, target, id, made, problem)
	})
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

// Provisioning plans a device baseline change for one module. No I/O.
func (device *Device) Provisioning(module, level, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		name := args.text(module, "module")
		wanted := args.text(level, "provisioning level")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_provisioning(ptr, name, wanted, id, made, problem)
	})
}

// FirstContactPassword drafts an expired management password replacement
// from two versioned credential tokens. No I/O.
func (device *Device) FirstContactPassword(current, replacement secret.SecretToken, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		old := args.secretToken(current)
		next := args.secretToken(replacement)
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_first_contact_password(ptr, old, next, id, made, problem)
	})
}

// Onboarding plans a device baseline deployment from reviewed DO JSON. The
// versioned document token is resolved at submission. The draft does no I/O.
func (device *Device) Onboarding(reviewed []byte, document secret.SecretToken, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		declaration := args.text(string(reviewed), "reviewed DO declaration")
		token := args.secretToken(document)
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_onboarding(ptr, declaration, token, id, made, problem)
	})
}

// ExtensionPackage drafts a device-scoped installation or removal of one
// exact extension RPM identity. No I/O.
func (device *Device) ExtensionPackage(action, packageName, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		operation := args.text(action, "package action")
		name := args.text(packageName, "package identity")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_extension_package(ptr, operation, name, id, made, problem)
	})
}

// ExtensionUpgrade drafts replacement of an exact installed extension RPM
// with another identity of the same name and architecture. No I/O.
func (device *Device) ExtensionUpgrade(previous, replacement, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		old := args.text(previous, "installed package identity")
		next := args.text(replacement, "replacement package identity")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_extension_upgrade(ptr, old, next, id, made, problem)
	})
}

// ExtensionWithDigest drafts a staged RPM install, or an upgrade if previous
// names the exact installed predecessor. The digest is hexadecimal SHA-256.
func (device *Device) ExtensionWithDigest(packageName, previous, digest, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		name := args.text(packageName, "staged package identity")
		old := args.optional(previous, "installed package identity")
		sha := args.text(digest, "package SHA-256 digest")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_extension_with_digest(ptr, name, old, sha, id, made, problem)
	})
}

// IAppsLXCreation drafts an unbound iApps LX block from a reviewed template.
// The versioned input reference is resolved only when the write qualifies.
func (device *Device) IAppsLXCreation(name, templateID string, generation uint64, inputs secret.SecretToken, owner, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		block := args.text(name, "iApps LX name")
		template := args.text(templateID, "template ID")
		ownerText := args.text(owner, "owner")
		token := args.secretToken(inputs)
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_iapps_lx_creation(ptr, block, template, C.uint64_t(generation), token, ownerText, id, made, problem)
	})
}

func (args *memory) secretToken(reference secret.SecretToken) *C.bigip_secret_token {
	token := (*C.bigip_secret_token)(args.alloc(C.sizeof_bigip_secret_token))
	token.secret = args.text(reference.Secret, "secret reference")
	token.source = args.optional(reference.Source, "secret source")
	token.version = args.optional(reference.Version, "secret version")
	return token
}

// IAppsLXInputUpdate drafts replacement of an existing block's protected
// inputs. The versioned reference is resolved only for a qualified write.
func (device *Device) IAppsLXInputUpdate(blockID string, inputs secret.SecretToken, owner, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		block := args.text(blockID, "block ID")
		ownerText := args.text(owner, "owner")
		token := args.secretToken(inputs)
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_iapps_lx_input_update(ptr, block, token, ownerText, id, made, problem)
	})
}

// IAppsLXLifecycle drafts activation, deactivation or deletion of one existing
// iApps LX workload block. No I/O.
func (device *Device) IAppsLXLifecycle(blockID, action, owner, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		block := args.text(blockID, "block ID")
		step := args.text(action, "lifecycle action")
		ownerText := args.text(owner, "owner")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_iapps_lx_lifecycle(ptr, block, step, ownerText, id, made, problem)
	})
}

// IAppCreation drafts a classic iApp from a reviewed template and a versioned
// input reference. It does not read the device or resolve parameters.
func (device *Device) IAppCreation(name, template string, generation uint64, parameters secret.SecretToken, owner, requestID string) (*Transaction, error) {
	return device.iappDeployment(name, template, generation, parameters, owner, requestID, false)
}

// IAppReconfiguration reruns the reviewed template of an existing classic iApp.
func (device *Device) IAppReconfiguration(name, template string, generation uint64, parameters secret.SecretToken, owner, requestID string) (*Transaction, error) {
	return device.iappDeployment(name, template, generation, parameters, owner, requestID, true)
}

func (device *Device) iappDeployment(name, template string, generation uint64, parameters secret.SecretToken, owner, requestID string, reconfigure bool) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		service := args.text(name, "iApp name")
		reviewed := args.text(template, "template path")
		ownerText := args.text(owner, "owner")
		token := args.secretToken(parameters)
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		if reconfigure {
			return C.bigip_device_iapp_reconfiguration(ptr, service, reviewed, C.uint64_t(generation), token, ownerText, id, made, problem)
		}
		return C.bigip_device_iapp_creation(ptr, service, reviewed, C.uint64_t(generation), token, ownerText, id, made, problem)
	})
}

// IAppRetirement drafts irreversible retirement of one classic iApp service.
func (device *Device) IAppRetirement(name, owner, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		service := args.text(name, "iApp name")
		ownerText := args.text(owner, "owner")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_iapp_retirement(ptr, service, ownerText, id, made, problem)
	})
}

// DeclaredWorkload plans a Declarative API workload from JSON. No I/O.
func (device *Device) DeclaredWorkload(document []byte, owner, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		content := args.text(string(document), "Declarative API workload document")
		name := args.text(owner, "owner")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_declared_workload(ptr, content, name, id, made, problem)
	})
}

// AS3Workload drafts deployment for one AS3 tenant from JSON. The declaration
// owns the entire tenant partition. This method performs no I/O.
func (device *Device) AS3Workload(document []byte, tenant, owner, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		content := args.text(string(document), "AS3 declaration")
		scope := args.text(tenant, "AS3 tenant")
		name := args.text(owner, "owner")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_as3_workload(ptr, content, scope, name, id, made, problem)
	})
}

// DeclaredRetirement drafts irreversible retirement of one Declarative API application at
// /partition/name with an explicit owner. No I/O.
func (device *Device) DeclaredRetirement(path, owner, requestID string) (*Transaction, error) {
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		application := args.text(path, "Declarative API application path")
		ownerText := args.text(owner, "owner")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_declared_retirement(ptr, application, ownerText, id, made, problem)
	})
}

// Workload compiles a native workload document in YAML or JSON for this
// device. Placement maps the document's roles to authorities. No I/O.
func (device *Device) Workload(document []byte, placement map[string]string, requestID string) (*Transaction, error) {
	if placement == nil {
		placement = map[string]string{}
	}
	bindings, err := json.Marshal(placement)
	if err != nil {
		return nil, err
	}
	return device.transaction(func(ptr *C.bigip_device, args *memory, made **C.bigip_transaction, problem **C.bigip_error) C.bigip_result {
		content := args.text(string(document), "native workload document")
		roles := args.text(string(bindings), "placement")
		id := args.optional(requestID, "request ID")
		if args.err != nil {
			return C.BIGIP_FAILED
		}
		return C.bigip_device_workload(ptr, content, roles, id, made, problem)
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
