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
	"unsafe"
)

// Run is the handle of an admitted operation. Use [Run.Status] to inspect the
// journal or [Run.Outcome] to continue the run. [Run.Close] releases the
// handle. Use [Run.Stop] to request a stop at the next safe point.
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
	copied := RunStatus{
		ID:       goText(C.bigip_run_status_id(status)),
		State:    goText(C.bigip_run_status_state(status)),
		Attempts: uint32(C.bigip_run_status_attempts(status)),
	}
	if cause := C.bigip_run_status_cause(status); cause != nil {
		copied.Cause = lent(cause)
	}
	return copied
}

func ownedStatus(found unsafe.Pointer) RunStatus {
	defer freeStatus(found)
	return runStatus((*C.bigip_run_status)(found))
}

// Status reads a [RunStatus] from the journal without contacting the device.
// Use [Run.Outcome] to continue the operation.
func (run *Run) Status(ctx context.Context) (RunStatus, error) {
	found, err := run.wait(ctx, func(ptr *C.bigip_run, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_run_status_of(ptr, call, (**C.bigip_run_status)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return RunStatus{}, err
	}
	return ownedStatus(found), nil
}

// Outcome continues the existing run or returns its recorded outcome. It blocks
// the caller until it has an outcome, is in doubt, or its wait ends. A context
// deadline limits this wait. Call Outcome again with a fresh context for the
// same run.
func (run *Run) Outcome(ctx context.Context) (*Outcome, error) {
	found, err := run.wait(ctx, func(ptr *C.bigip_run, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_run_outcome(ptr, call, (**C.bigip_outcome)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return nil, err
	}
	return newOutcome((*C.bigip_outcome)(found)), nil
}

// Stop requests a stop at a safe point and returns the recorded status.
// After a possible submission, it can return the existing state, including
// in-doubt. Use [Run.Outcome] to resolve an uncertain result. Use
// [Outcome.Revert] for a checked inverse of a committed change.
func (run *Run) Stop(ctx context.Context) (RunStatus, error) {
	found, err := run.wait(ctx, func(ptr *C.bigip_run, call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
		return C.bigip_run_stop(ptr, call, (**C.bigip_run_status)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		return RunStatus{}, err
	}
	return ownedStatus(found), nil
}
