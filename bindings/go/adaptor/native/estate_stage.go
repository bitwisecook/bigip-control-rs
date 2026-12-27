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
	"unsafe"
)

// EstateStageOptions names the stage, its ordered authorities and its
// failure policy. An empty policy selects revert.
type EstateStageOptions struct {
	Release     string
	Stage       string
	Authorities []string
	Policy      string
}

// EstateStage is a draft that coordinates device transactions in one journal.
type EstateStage struct{ native *WorkloadStage }

// Stage starts a draft in authority order. It sends no device request.
func (estate *Estate) Stage(options EstateStageOptions) (*EstateStage, error) {
	ptr, ok := estate.h.use()
	if !ok {
		return nil, closedError("estate")
	}
	defer estate.h.done()
	var args memory
	defer args.release()
	release := args.text(options.Release, "release")
	stage := args.text(options.Stage, "stage")
	authorities := args.texts(options.Authorities, "authority")
	policy := args.optional(options.Policy, "release policy")
	if args.err != nil {
		return nil, args.err
	}
	var made *C.bigip_estate_tx
	var problem *C.bigip_error
	if C.bigip_estate_transaction((*C.bigip_estate)(ptr), release, stage, authorities,
		C.size_t(len(options.Authorities)), policy, &made, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return &EstateStage{native: newWorkloadStage(made)}, nil
}

// ID returns the stage journal ID, including before preparation.
func (stage *EstateStage) ID() string { return stage.native.ID() }

// Close frees the draft handle.
func (stage *EstateStage) Close() error { return stage.native.Close() }

// UseDraft copies an unsubmitted device transaction into its participant.
// It sends no device request.
func (stage *EstateStage) UseDraft(draft *Transaction) error {
	ptr, ok := stage.native.h.use()
	if !ok {
		return closedError("estate stage")
	}
	defer stage.native.h.done()
	tx, err := draft.open()
	if err != nil {
		return err
	}
	defer draft.h.done()
	var problem *C.bigip_error
	if C.bigip_estate_transaction_use_draft((*C.bigip_estate_tx)(ptr), (*C.bigip_transaction)(tx),
		&problem) != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

// Preview reads the participants and returns the checked plans and traffic guarantee.
func (stage *EstateStage) Preview(ctx context.Context) (EstateStagePreview, error) {
	return stage.native.PreviewTyped(ctx)
}

// Prepare prepares each participant and stops before the durable decision.
func (stage *EstateStage) Prepare(ctx context.Context) (*PreparedEstateStage, error) {
	ptr, ok := stage.native.h.use()
	if !ok {
		return nil, closedError("estate stage")
	}
	raw, err := wait(ctx, []*handle{stage.native.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_transaction_prepare((*C.bigip_estate_tx)(ptr), call,
				(**C.bigip_prepared_estate)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	prepared := &PreparedEstateStage{id: stage.ID(), h: newHandle(raw, freePreparedEstateStage)}
	runtime.SetFinalizer(prepared, (*PreparedEstateStage).Close)
	return prepared, nil
}

// Commit prepares the stage, records the decision and switches the participants.
// After an uncertain result, check the original stage ID in the journal.
func (stage *EstateStage) Commit(ctx context.Context) ([]EstateParticipantOutcome, error) {
	return stage.native.CommitTyped(ctx)
}

// PreparedEstateStage is a stage that is ready to commit or stop.
type PreparedEstateStage struct {
	id string
	h  *handle
}

func freePreparedEstateStage(ptr unsafe.Pointer) {
	C.bigip_prepared_estate_free((*C.bigip_prepared_estate)(ptr))
}

// ID returns the stage journal ID.
func (prepared *PreparedEstateStage) ID() string { return prepared.id }

// Close frees this handle. Estate recovery can abort an unfinished stage
// that has no durable decision.
func (prepared *PreparedEstateStage) Close() error {
	prepared.h.close()
	return nil
}

func (prepared *PreparedEstateStage) execute(ctx context.Context,
	run func(*C.bigip_prepared_estate, *C.bigip_call, **C.char, **C.bigip_error) C.bigip_result,
) ([]byte, error) {
	ptr, ok := prepared.h.use()
	if !ok {
		return nil, closedError("prepared estate stage")
	}
	raw, err := wait(ctx, []*handle{prepared.h}, &memory{},
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return run((*C.bigip_prepared_estate)(ptr), call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	body := (*C.char)(raw)
	defer C.bigip_text_free(body)
	return []byte(goText(body)), nil
}

// Commit records the decision and switches the participants. If the wait
// ends, use the original stage ID and journal to check the stage.
func (prepared *PreparedEstateStage) Commit(ctx context.Context) ([]EstateParticipantOutcome, error) {
	body, err := prepared.execute(ctx,
		func(ptr *C.bigip_prepared_estate, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_prepared_estate_commit(ptr, call, out, problem)
		})
	return decodeEstateStageCommit(prepared.ID(), body, err)
}

// Stop aborts before the durable decision and returns the journal status.
func (prepared *PreparedEstateStage) Stop(ctx context.Context) (WorkloadStageStatus, error) {
	body, err := prepared.execute(ctx,
		func(ptr *C.bigip_prepared_estate, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_prepared_estate_stop(ptr, call, out, problem)
		})
	var result WorkloadStageStatus
	if err != nil {
		return result, err
	}
	err = json.Unmarshal(body, &result)
	return result, err
}
