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
	"unsafe"
)

// OnboardingExtension reads the Declarative Onboarding extension of the device.
// A device without it gives an error of the class not-found.
func (device *Device) OnboardingExtension(ctx context.Context) (OnboardingExtension, error) {
	return onboardingReport[OnboardingExtension](ctx, device, nil, "",
		func(ptr *C.bigip_device, _ *C.char, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_onboarding_extension(ptr, call, out, problem)
		})
}

// OnboardingPreview reads the scope of a deployment of a Declarative Onboarding
// document in JSON. It changes nothing. Declarative Onboarding also changes
// objects that the document does not name, and the preview can miss some.
func (device *Device) OnboardingPreview(ctx context.Context, document []byte) (OnboardingPreview, error) {
	return onboardingReport[OnboardingPreview](ctx, device, document, "Declarative Onboarding document",
		func(ptr *C.bigip_device, text *C.char, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_onboarding_preview(ptr, text, call, out, problem)
		})
}

// OnboardingChanges reads the objects that a Declarative Onboarding document
// names, and gives each native field that the document sets, with the values of
// now and after. It changes nothing.
func (device *Device) OnboardingChanges(ctx context.Context, document []byte) (OnboardingChanges, error) {
	return onboardingReport[OnboardingChanges](ctx, device, document, "Declarative Onboarding document",
		func(ptr *C.bigip_device, text *C.char, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_onboarding_changes(ptr, text, call, out, problem)
		})
}

// OnboardingTask reads one task of Declarative Onboarding from its UUID. It
// starts no task.
func (device *Device) OnboardingTask(ctx context.Context, id string) (OnboardingTask, error) {
	return onboardingReport[OnboardingTask](ctx, device, []byte(id), "task ID",
		func(ptr *C.bigip_device, text *C.char, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_onboarding_task(ptr, text, call, out, problem)
		})
}

func onboardingReport[Report any](
	ctx context.Context, device *Device, input []byte, what string,
	read func(*C.bigip_device, *C.char, *C.bigip_call, **C.char, **C.bigip_error) C.bigip_result,
) (Report, error) {
	var report, none Report
	ptr, ok := device.h.use()
	if !ok {
		return none, closedError("device")
	}
	args := &memory{}
	var text *C.char
	if what != "" {
		text = args.text(string(input), what)
	}
	result, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return read((*C.bigip_device)(ptr), text, call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return none, err
	}
	raw := (*C.char)(result)
	defer C.bigip_text_free(raw)
	if err := json.Unmarshal([]byte(goText(raw)), &report); err != nil {
		return none, err
	}
	return report, nil
}
