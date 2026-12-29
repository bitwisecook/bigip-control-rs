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
	"time"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

// RRDHistory reads one bounded history window from a verified REST member.
// The login needs access to its REST utility. The context controls the wait.
// The returned rows and metadata remain valid after the connection closes.
func (driver RestDriver) RRDHistory(ctx context.Context, providers Providers, query profile.RRDQuery) (profile.RRDSample, error) {
	start, end := query.Start.Unix(), query.End.Unix()
	if start <= 0 || end <= start || query.Start.Nanosecond() != 0 || query.End.Nanosecond() != 0 {
		return profile.RRDSample{}, argumentError("RRD history requires an increasing absolute time window at whole-second precision")
	}
	made, err := driver.make("the device")
	if err != nil {
		return profile.RRDSample{}, err
	}
	defer C.bigip_driver_free(made)

	held := C.bigip_providers_in_memory()
	defer C.bigip_providers_free(held)
	if err := providers.install(held); err != nil {
		return profile.RRDSample{}, err
	}

	args := &memory{}
	input := (*C.bigip_rrd_query)(args.alloc(C.sizeof_bigip_rrd_query))
	*input = C.bigip_rrd_query{
		dataset: C.bigip_rrd_dataset(query.Dataset), start: C.uint64_t(start),
		end: C.uint64_t(end), resolution: C.uint32_t(query.ResolutionSeconds),
	}
	handle, err := wait(ctx, nil, args, func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_rrd_history(made, held, input, call, (**C.bigip_rrd_sample)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return profile.RRDSample{}, err
	}
	sample := (*C.bigip_rrd_sample)(handle)
	defer C.bigip_rrd_sample_free(sample)
	return copyRRD(sample)
}

func copyRRD(sample *C.bigip_rrd_sample) (profile.RRDSample, error) {
	badSample := &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "invalid native RRD sample"}
	var info C.bigip_rrd_info
	if !bool(C.bigip_rrd_sample_info(sample, &info)) {
		return profile.RRDSample{}, badSample
	}
	out := profile.RRDSample{
		Device: profile.DeviceIdentity{
			Member:  string(bytesOf(info.device.member)),
			Version: string(bytesOf(info.device.version)),
			Build:   string(bytesOf(info.device.build)),
		},
		Query: profile.RRDQuery{
			Dataset:           profile.RRDDataset(info.query.dataset),
			Start:             time.Unix(int64(info.query.start), 0).UTC(),
			End:               time.Unix(int64(info.query.end), 0).UTC(),
			ResolutionSeconds: uint32(info.query.resolution),
		},
		ReadStartedAt: time.UnixMilli(int64(info.read_started_at_ms)).UTC(),
		Columns:       [2]string{string(bytesOf(info.columns[0])), string(bytesOf(info.columns[1]))},
		Rows:          make([]profile.RRDRow, 0, info.count),
	}
	if bool(info.observed_step_seconds.present) {
		step := uint64(info.observed_step_seconds.value)
		out.ObservedStepSeconds = &step
	}
	for i := range info.count {
		var raw C.bigip_rrd_row
		if !bool(C.bigip_rrd_sample_row(sample, i, &raw)) {
			return profile.RRDSample{}, badSample
		}
		row := profile.RRDRow{Time: time.Unix(int64(raw.unix_seconds), 0).UTC()}
		for column, number := range raw.values {
			if bool(number.present) {
				value := float64(number.value)
				row.Values[column] = &value
			}
		}
		out.Rows = append(out.Rows, row)
	}
	return out, nil
}
