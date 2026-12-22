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
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/declared"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/tmsh"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

// Inspect sends one read-only request to a route of the catalogue. An HTTP
// error status is a response, and not an error.
func (driver RestDriver) Inspect(ctx context.Context, providers Providers, inspection rest.RESTInspection) (rest.Response, error) {
	var response rest.Response
	err := invoke(ctx, driver, providers, "rest_inspect", inspection, &response)
	return response, err
}

// SampleRuleTiming reads the timing counters of an iRule. If the device changes
// during the read, the sample fails.
func (driver RestDriver) SampleRuleTiming(ctx context.Context, providers Providers, rule model.ObjectPath) (profile.TimingSample, error) {
	input := struct {
		Rule model.ObjectPath `json:"rule"`
	}{rule}
	var sample profile.TimingSample
	err := invoke(ctx, driver, providers, "profile_timing_sample", input, &sample)
	return sample, err
}

// SampleConnections reads the two legs of the connections to a listener port.
// The account must have permission to read the connection table. If the device
// changes during the read, the sample fails.
func (driver RestDriver) SampleConnections(ctx context.Context, providers Providers, listenerPort uint16) (profile.ConnectionSample, error) {
	input := struct {
		ListenerPort uint16 `json:"listener_port"`
	}{listenerPort}
	var result struct {
		Device profile.DeviceIdentity `json:"device"`
		Table  struct {
			Connections []profile.Connection `json:"connections"`
			Warning     *string              `json:"warning"`
		} `json:"table"`
	}
	if err := invoke(ctx, driver, providers, "connection_sample", input, &result); err != nil {
		return profile.ConnectionSample{}, err
	}
	return profile.ConnectionSample{
		Device: result.Device,
		Table:  profile.ConnectionTable{ListenerPort: listenerPort, Connections: result.Table.Connections, Warning: result.Table.Warning},
	}, nil
}

// DeclaredApplications reads the path of each application of the Declarative
// API. If the device changes during the read, the read fails.
func (driver RestDriver) DeclaredApplications(ctx context.Context, providers Providers) (declared.DeclaredApplications, error) {
	var result declared.DeclaredApplications
	err := invoke(ctx, driver, providers, "declared_applications", struct{}{}, &result)
	return result, err
}

// DeclaredApplication reads an application as it is now.
func (driver RestDriver) DeclaredApplication(ctx context.Context, providers Providers, application model.ObjectPath) (declared.DeclaredApplicationRead, error) {
	input := struct {
		Application model.ObjectPath `json:"application"`
	}{application}
	var result declared.DeclaredApplicationRead
	err := invoke(ctx, driver, providers, "declared_application", input, &result)
	return result, err
}

// CheckDeclared finds what prevents a plan on this device. It changes nothing.
func (driver RestDriver) CheckDeclared(ctx context.Context, providers Providers, plan declared.DeclaredPlan) (declared.DeclaredCheck, error) {
	input := struct {
		Previous *declared.Declaration `json:"previous"`
		Desired  *declared.Declaration `json:"desired"`
	}{plan.Previous, plan.Desired}
	var result declared.DeclaredCheck
	err := invoke(ctx, driver, providers, "declared_check", input, &result)
	return result, err
}

// Read reads any component of tmsh: its configuration, its state or its manual
// page.
func (driver TmshDriver) Read(ctx context.Context, providers Providers, query tmsh.TmshQuery) (tmsh.TmshOutput, error) {
	input := struct {
		Query tmsh.TmshQuery `json:"query"`
	}{query}
	var output tmsh.TmshOutput
	err := invoke(ctx, driver, providers, "tmsh_read", input, &output)
	return output, err
}

// PreviewEstate reads each authority through its drivers and compares the result
// with the manifest. If a driver cannot connect or a read fails, the steps that
// depend on it are blocked. No driver reports an owner or proves absence, so an
// object that differs or is not there is also blocked. Each authority has one
// REST, tmsh or archive driver.
func (drivers Drivers) PreviewEstate(ctx context.Context, providers Providers, manifest estate.Manifest) (estate.ConnectedPreview, error) {
	var preview estate.ConnectedPreview
	table, err := drivers.table()
	if err != nil {
		return preview, err
	}
	defer C.bigip_drivers_free(table)
	input := struct {
		Manifest estate.Manifest `json:"manifest"`
		Drivers  struct{}        `json:"drivers"`
	}{Manifest: manifest}
	_, err = request(ctx, providers, "estate_preview_drivers", input, &preview,
		func(held *C.bigip_providers, text *C.char, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_drivers_invoke(table, held, text, call, out, problem)
		})
	return preview, err
}

// Model gives the typed model of the view, with links between the objects and
// drafts. It does no I/O. The client runs the drafts.
func (view *View) Model(client bigip.Client) (*model.View, error) {
	native, ok := view.native.(*libraryView)
	if !ok {
		return nil, closedError("view")
	}
	ptr, ok := native.h.use()
	if !ok {
		return nil, closedError("view")
	}
	defer native.h.done()
	var text *C.char
	var problem *C.bigip_error
	if C.bigip_view_json((*C.bigip_view)(ptr), &text, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	defer C.bigip_text_free(text)
	return model.ReadView(client, []byte(goText(text)))
}

// invoke runs one operation of the binding protocol on the connection of a
// driver. The driver of the library lives only during the call.
func invoke(ctx context.Context, driver Driver, providers Providers, operation string, input, result any) error {
	_, err := attempt(ctx, driver, providers, operation, input, result)
	return err
}

// attempt also reports whether the library got the request. Before that, nothing
// goes to the device.
func attempt(ctx context.Context, driver Driver, providers Providers, operation string, input, result any) (bool, error) {
	made, err := driver.make("the device")
	if err != nil {
		return false, err
	}
	defer C.bigip_driver_free(made)
	return request(ctx, providers, operation, input, result,
		func(held *C.bigip_providers, text *C.char, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_driver_invoke(made, held, text, call, out, problem)
		})
}

func request(ctx context.Context, providers Providers, operation string, input, result any,
	send func(*C.bigip_providers, *C.char, *C.bigip_call, **C.char, **C.bigip_error) C.bigip_result,
) (bool, error) {
	encoded, err := wire.Encode(operation, input)
	if err != nil {
		return false, err
	}
	// The request can contain the value of a secret.
	defer clear(encoded)
	// A raw call has no run, so it does not open the journal.
	held := C.bigip_providers_in_memory()
	defer C.bigip_providers_free(held)
	if err := providers.install(held); err != nil {
		return false, err
	}
	args := &memory{}
	block := args.alloc(uintptr(len(encoded) + 1))
	text := unsafe.Slice((*byte)(block), len(encoded))
	copy(text, encoded)
	args.cleanup = append(args.cleanup, func() { clear(text) })
	raw, err := wait(ctx, nil, args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return send(held, (*C.char)(block), call, (**C.char)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return true, err
	}
	reply := (*C.char)(raw)
	defer C.bigip_text_free(reply)
	return true, wire.Decode([]byte(goText(reply)), result)
}
