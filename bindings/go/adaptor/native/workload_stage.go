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

// WorkloadStageOptions identifies an ordered stage of a native workload.
// Scope binds the host's management endpoints to the journalled intent.
type WorkloadStageOptions struct {
	Release            string
	Stage              string
	Authorities        []string
	Policy             string
	Document           []byte
	Placement          map[string]string
	Scope              string
	AcceptIrreversible bool
	ConfigSync         []WorkloadStageSyncGroup
}

// WorkloadStageSyncGroup configures a manual ConfigSync participant under the
// hold policy. Only the writer belongs in the stage's authority order.
type WorkloadStageSyncGroup struct {
	Writer              string
	Before              ConfigSyncTarget
	TrafficGroup        string
	AcceptReceivingSave bool
}

// WorkloadStage is a checked native workload and its estate journal identity.
type WorkloadStage struct {
	h  *handle
	id string
}

// WorkloadStage compiles a native workload and assigns its authority plans to
// this stage. It does no device I/O.
func (estate *Estate) WorkloadStage(options WorkloadStageOptions) (*WorkloadStage, error) {
	ptr, ok := estate.h.use()
	if !ok {
		return nil, closedError("estate")
	}
	defer estate.h.done()
	placement := options.Placement
	if placement == nil {
		placement = map[string]string{}
	}
	bindings, err := json.Marshal(placement)
	if err != nil {
		return nil, err
	}
	var args memory
	defer args.release()
	release := args.text(options.Release, "release")
	stage := args.text(options.Stage, "stage")
	authorities := args.texts(options.Authorities, "authority")
	policy := args.optional(options.Policy, "release policy")
	document := args.text(string(options.Document), "native workload document")
	roles := args.text(string(bindings), "placement")
	scope := args.text(options.Scope, "workload scope")
	if args.err != nil {
		return nil, args.err
	}
	var made *C.bigip_estate_tx
	var problem *C.bigip_error
	if C.bigip_estate_transaction((*C.bigip_estate)(ptr), release, stage, authorities,
		C.size_t(len(options.Authorities)), policy, &made, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	if C.bigip_estate_transaction_use_scoped_workload(made, document, roles, scope,
		C.bool(options.AcceptIrreversible), &problem) != C.BIGIP_SUCCEEDED {
		C.bigip_estate_transaction_free(made)
		return nil, failure(problem)
	}
	for _, group := range options.ConfigSync {
		if err := attachWorkloadSyncGroup(made, group); err != nil {
			C.bigip_estate_transaction_free(made)
			return nil, err
		}
	}
	return newWorkloadStage(made), nil
}

func newWorkloadStage(made *C.bigip_estate_tx) *WorkloadStage {
	opened := &WorkloadStage{
		id: goText(C.bigip_estate_transaction_id(made)),
		h: newHandle(unsafe.Pointer(made), func(p unsafe.Pointer) {
			C.bigip_estate_transaction_free((*C.bigip_estate_tx)(p))
		}),
	}
	runtime.SetFinalizer(opened, (*WorkloadStage).Close)
	return opened
}

func attachWorkloadSyncGroup(draft *C.bigip_estate_tx, group WorkloadStageSyncGroup) error {
	before, err := json.Marshal(group.Before)
	if err != nil {
		return err
	}
	var args memory
	defer args.release()
	writer := args.text(group.Writer, "ConfigSync writer")
	audit := args.text(string(before), "ConfigSync prior revision")
	traffic := args.optional(group.TrafficGroup, "traffic group")
	if args.err != nil {
		return args.err
	}
	var problem *C.bigip_error
	if C.bigip_estate_transaction_sync_group(draft, writer, audit, traffic,
		C.bool(group.AcceptReceivingSave), &problem) != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

// ID returns the durable estate journal identifier.
func (stage *WorkloadStage) ID() string { return stage.id }

// Close frees the stage handle.
func (stage *WorkloadStage) Close() error {
	stage.h.close()
	return nil
}

// WorkloadStageParticipant reports the journal phase of one authority.
type WorkloadStageParticipant struct {
	Name  string `json:"name"`
	Phase string `json:"phase"`
}

// WorkloadStageFailure is the first recorded participant refusal.
type WorkloadStageFailure struct {
	Name    string `json:"name"`
	Code    string `json:"code"`
	Message string `json:"message"`
}

// WorkloadStageStatus reports the durable decision and participant progress.
type WorkloadStageStatus struct {
	ID           string                             `json:"id"`
	State        string                             `json:"state"`
	Epoch        uint64                             `json:"epoch"`
	Decided      bool                               `json:"decided"`
	Approval     string                             `json:"workload_approval"`
	Participants []WorkloadStageParticipant         `json:"participants"`
	FirstFailure *WorkloadStageFailure              `json:"first_failure"`
	ConfigSync   map[string]WorkloadStageSyncStatus `json:"config_sync"`
	Closed       *StageClosure                      `json:"closed"`
}

// StageClosure is the decision of a person to end a stage with
// Estate.CloseStage. At is in seconds since 1970.
type StageClosure struct {
	Actor  string `json:"actor"`
	Reason string `json:"reason"`
	At     uint64 `json:"at"`
}

// WorkloadStageSyncStatus reports the writer revision captured before the push,
// subsequent peer readback, and the member serving that revision.
type WorkloadStageSyncStatus struct {
	Before       ConfigSyncTarget    `json:"before"`
	TrafficGroup string              `json:"traffic_group"`
	Expected     *ConfigSyncRevision `json:"expected"`
	Evidence     *ConfigSyncEvidence `json:"evidence"`
	Serving      string              `json:"serving"`
}

// Status reads this stage after checking the intent and scope. No record
// returns nil. The call does no device I/O.
func (stage *WorkloadStage) Status() (*WorkloadStageStatus, error) {
	ptr, ok := stage.h.use()
	if !ok {
		return nil, closedError("workload stage")
	}
	defer stage.h.done()
	var out *C.char
	var problem *C.bigip_error
	if C.bigip_estate_transaction_workload_status((*C.bigip_estate_tx)(ptr), &out, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	defer C.bigip_text_free(out)
	var result *WorkloadStageStatus
	err := json.Unmarshal([]byte(goText(out)), &result)
	return result, err
}

// Preview describes the guarantee, checked participant plans and prior group
// evidence as JSON. Its approval binds the reviewed workload and group intent.
func (stage *WorkloadStage) Preview(ctx context.Context) ([]byte, error) {
	return stage.execute(ctx,
		func(ptr *C.bigip_estate_tx, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_transaction_preview(ptr, call, out, problem)
		})
}

// PreviewTyped returns the same checked preview as [WorkloadStage.Preview]
// with typed participants, a traffic guarantee and optional group evidence.
func (stage *WorkloadStage) PreviewTyped(ctx context.Context) (EstateStagePreview, error) {
	body, err := stage.Preview(ctx)
	return decodeEstateStagePreview(stage.ID(), body, err)
}

// PreviewConfigSync reads the prior group evidence keyed by writer.
func (stage *WorkloadStage) PreviewConfigSync(ctx context.Context) (map[string]ConfigSyncEvidence, error) {
	data, err := stage.execute(ctx,
		func(ptr *C.bigip_estate_tx, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_transaction_sync_preview(ptr, call, out, problem)
		})
	if err != nil {
		return nil, err
	}
	var evidence map[string]ConfigSyncEvidence
	err = json.Unmarshal(data, &evidence)
	return evidence, err
}

// Commit prepares the participants and switches them after the durable
// decision. It returns an array of participant outcomes as JSON.
func (stage *WorkloadStage) Commit(ctx context.Context) ([]byte, error) {
	return stage.execute(ctx,
		func(ptr *C.bigip_estate_tx, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_transaction_commit(ptr, call, out, problem)
		})
}

// CommitTyped prepares and switches the stage once and returns the typed
// outcomes. Use the original stage ID and journal after an uncertain result.
func (stage *WorkloadStage) CommitTyped(ctx context.Context) ([]EstateParticipantOutcome, error) {
	body, err := stage.Commit(ctx)
	return decodeEstateStageCommit(stage.ID(), body, err)
}

// CommitApproved prepares and switches the stage only when its participant
// previews still match the digest returned by Preview.
func (stage *WorkloadStage) CommitApproved(ctx context.Context, approval string) ([]byte, error) {
	args := &memory{}
	reviewed := args.text(approval, "workload approval digest")
	return stage.executeWith(ctx, args,
		func(ptr *C.bigip_estate_tx, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_transaction_commit_approved_workload(ptr, reviewed, call, out, problem)
		})
}

// CommitApprovedTyped checks the approval before switching the stage once and
// returns typed participant outcomes.
func (stage *WorkloadStage) CommitApprovedTyped(ctx context.Context, approval string) ([]EstateParticipantOutcome, error) {
	body, err := stage.CommitApproved(ctx, approval)
	return decodeEstateStageCommit(stage.ID(), body, err)
}

// Recover resolves only this stage after checking its intent and scope.
func (stage *WorkloadStage) Recover(ctx context.Context) (*WorkloadStageStatus, error) {
	data, err := stage.execute(ctx,
		func(ptr *C.bigip_estate_tx, call *C.bigip_call, out **C.char, problem **C.bigip_error) C.bigip_result {
			return C.bigip_estate_transaction_recover_workload(ptr, call, out, problem)
		})
	if err != nil {
		return nil, err
	}
	var result *WorkloadStageStatus
	err = json.Unmarshal(data, &result)
	return result, err
}

type stageCall func(*C.bigip_estate_tx, *C.bigip_call, **C.char, **C.bigip_error) C.bigip_result

func (stage *WorkloadStage) execute(ctx context.Context, run stageCall) ([]byte, error) {
	return stage.executeWith(ctx, &memory{}, run)
}

func (stage *WorkloadStage) executeWith(ctx context.Context, args *memory, run stageCall) ([]byte, error) {
	ptr, ok := stage.h.use()
	if !ok {
		args.release()
		return nil, closedError("workload stage")
	}
	raw, err := wait(ctx, []*handle{stage.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return run((*C.bigip_estate_tx)(ptr), call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return nil, err
	}
	body := (*C.char)(raw)
	defer C.bigip_text_free(body)
	return []byte(goText(body)), nil
}
