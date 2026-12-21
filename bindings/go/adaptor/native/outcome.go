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

// Audit returns the durable readback evidence as JSON, or nil when there is no audit.
func (outcome *Outcome) Audit() []byte {
	ptr, ok := outcome.h.use()
	if !ok {
		return nil
	}
	defer outcome.h.done()
	value := goText(C.bigip_outcome_audit((*C.bigip_outcome)(ptr)))
	if value == "" {
		return nil
	}
	return []byte(value)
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
