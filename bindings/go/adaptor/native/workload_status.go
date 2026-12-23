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

// The states of an object of a workload.
const (
	StateAvailable = "available"
	StateOffline   = "offline"
	StateAbsent    = "absent"
	StateUnknown   = "unknown"
)

// ObjectStatus is the state of an object, or of an entry of one, that a native
// workload writes. NoStatus tells why a state is unknown: unsupported, denied,
// not-reported or other. The last three fields have the words of the device,
// and are nil when it gave none. A disabled object can be available.
type ObjectStatus struct {
	Object       StatisticsObject `json:"object"`
	State        string           `json:"state"`
	NoStatus     *string          `json:"no_status"`
	Availability *string          `json:"availability"`
	Enabled      *string          `json:"enabled"`
	Reason       *string          `json:"reason"`
}

// WorkloadStatus reads the state that the device reports for each object that a
// native YAML or JSON workload writes, in the order of the plan. It changes no
// run. Placement is as for [Device.Workload].
func (device *Device) WorkloadStatus(ctx context.Context, document []byte, placement map[string]string) ([]ObjectStatus, error) {
	if placement == nil {
		placement = map[string]string{}
	}
	bindings, err := json.Marshal(placement)
	if err != nil {
		return nil, err
	}
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("device")
	}
	args := &memory{}
	content := args.text(string(document), "native workload document")
	roles := args.text(string(bindings), "placement")
	result, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_workload_status((*C.bigip_device)(ptr), content, roles, call,
				(**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	raw := (*C.char)(result)
	defer C.bigip_text_free(raw)
	var report []ObjectStatus
	if err := json.Unmarshal([]byte(goText(raw)), &report); err != nil {
		return nil, err
	}
	return report, nil
}
