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
