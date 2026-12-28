// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

import (
	"encoding/json"
	"errors"
	"fmt"
)

// EstateGuaranteeKind describes what traffic can see during a stage switch.
type EstateGuaranteeKind string

const (
	// EstateMixedVersions permits traffic to see both versions during the switch.
	EstateMixedVersions EstateGuaranteeKind = "mixed-versions"
	// EstateAtomicForTraffic switches each path after its devices are ready.
	EstateAtomicForTraffic EstateGuaranteeKind = "atomic-for-traffic"
)

// EstateGuarantee gives the switch order for mixed versions or the paths
// for an atomic traffic switch. An older client can receive a new Kind.
type EstateGuarantee struct {
	Kind  EstateGuaranteeKind `json:"kind"`
	Order []string            `json:"order"`
	Paths []string            `json:"paths"`
}

// EstateStagePreview contains the checked plans in switch order. Approval is
// present for a workload stage. ConfigSync is keyed by writer authority.
type EstateStagePreview struct {
	Guarantee    EstateGuarantee               `json:"guarantee"`
	Participants []EstateParticipantPreview    `json:"participants"`
	Approval     string                        `json:"approval"`
	ConfigSync   map[string]ConfigSyncEvidence `json:"config_sync"`
}

// EstateParticipantPreview names a participant and its checked plan.
type EstateParticipantPreview struct {
	Name    string     `json:"name"`
	Preview EstatePlan `json:"preview"`
}

// EstatePlan is the stored preview of a participant. Blockers are native
// error codes. Check them before preparing a stage. Entries, CreationClaims
// and TypedIntent keep the stored forms for inspection.
type EstatePlan struct {
	Differences    []EstatePlanDifference `json:"differences"`
	Units          []EstatePlanUnit       `json:"units"`
	Blockers       []string               `json:"blockers"`
	Irreversible   []EstatePlanNotice     `json:"irreversible"`
	InPlace        []EstatePlanNotice     `json:"in_place"`
	Groups         []EstatePlanGroup      `json:"groups"`
	Entries        []json.RawMessage      `json:"entries"`
	Preserved      []EstateObjectKey      `json:"preserved"`
	Warnings       []EstatePlanNotice     `json:"warnings"`
	Requirements   []string               `json:"requirements"`
	CreationClaims json.RawMessage        `json:"creation_claims"`
	TypedIntent    json.RawMessage        `json:"typed_intent"`
}

// EstateObjectKey identifies an object or part in a stored plan or audit.
// Name is nil for a singleton. Parent identifies the object that owns a part.
type EstateObjectKey struct {
	Kind   string           `json:"kind"`
	Name   *string          `json:"name"`
	Parent *EstateObjectKey `json:"parent"`
}

// EstatePlanDifference is one checked difference. Before and Edit.Value
// use the catalogue value representation and can contain composite values.
type EstatePlanDifference struct {
	Key            EstateObjectKey `json:"key"`
	Path           []string        `json:"path"`
	Before         json.RawMessage `json:"before"`
	Edit           EstatePlanEdit  `json:"edit"`
	Classification string          `json:"classification"`
	Baseline       *uint64         `json:"baseline"`
}

// EstatePlanEdit records the operation and its operands. A pending source
// or secret token is a reference. There is no secret value in the plan.
type EstatePlanEdit struct {
	Operation string                 `json:"op"`
	Value     json.RawMessage        `json:"value"`
	Pending   string                 `json:"pending"`
	Token     *EstateSecretReference `json:"token"`
	Evidence  string                 `json:"evidence"`
}

// EstateSecretReference identifies the versioned input to a secret edit.
type EstateSecretReference struct {
	Source  string `json:"source"`
	Secret  string `json:"secret"`
	Version string `json:"version"`
}

// EstatePlanNotice gives the reason and optional code and target of a step
// without an inverse, an in-place effect or a warning.
type EstatePlanNotice struct {
	Code   string `json:"code"`
	Target string `json:"target"`
	Reason string `json:"reason"`
}

// EstatePlanUnit describes one native write group. Guards, steps, expected
// readback and operations retain their stored forms. Each Needs tuple
// gives the kind, operation and route of a required capability.
type EstatePlanUnit struct {
	Key            EstateObjectKey   `json:"key"`
	Route          string            `json:"route"`
	Driver         string            `json:"driver"`
	Guarantee      string            `json:"guarantee"`
	Baseline       *uint64           `json:"baseline"`
	BaselineDigest string            `json:"baseline_digest"`
	Fence          string            `json:"fence"`
	Guard          []json.RawMessage `json:"guard"`
	Joined         []EstatePlanUnit  `json:"joined"`
	Steps          []json.RawMessage `json:"steps"`
	Footprint      []string          `json:"footprint"`
	Expect         []json.RawMessage `json:"expect"`
	Needs          [][3]string       `json:"needs"`
	Operations     []json.RawMessage `json:"operations"`
}

// EstatePlanGroup names a driver and the ordered conflict keys it carries.
type EstatePlanGroup struct {
	Driver string   `json:"driver"`
	Keys   []string `json:"keys"`
}

// EstateParticipantOutcome records a successful stage result for one
// participant. Committed reports whether this run made the change.
// When false, inspect the audit or original run for the available evidence.
// Attempt and Audit can be nil.
type EstateParticipantOutcome struct {
	Name      string       `json:"name"`
	Run       string       `json:"run"`
	Committed bool         `json:"committed"`
	Attempt   *string      `json:"attempt"`
	Audit     *EstateAudit `json:"audit"`
}

// EstateAuditVerdict describes the evidence for an attempt. An older
// client can receive a new verdict.
type EstateAuditVerdict string

const (
	AuditCommitted    EstateAuditVerdict = "committed"
	AuditIncomplete   EstateAuditVerdict = "incomplete"
	AuditDrifted      EstateAuditVerdict = "drifted"
	AuditIntegrity    EstateAuditVerdict = "integrity"
	AuditNotCommitted EstateAuditVerdict = "not-committed"
	AuditSatisfied    EstateAuditVerdict = "satisfied"
	AuditReadbackOnly EstateAuditVerdict = "readback-only"
	AuditInDoubt      EstateAuditVerdict = "in-doubt"
)

// EstateAudit contains the readback evidence kept by the original run.
type EstateAudit struct {
	Key             EstateObjectKey    `json:"key"`
	Attempt         string             `json:"attempt"`
	Verdict         EstateAuditVerdict `json:"verdict"`
	Source          string             `json:"source"`
	Revision        *uint64            `json:"revision"`
	FenceGeneration *uint64            `json:"fence_generation"`
	Fields          []EstateFieldAudit `json:"fields"`
}

// EstateFieldAudit compares the baseline, planned and readback images.
type EstateFieldAudit struct {
	Path     string `json:"path"`
	Baseline string `json:"baseline"`
	After    string `json:"after"`
	Current  string `json:"current"`
	Standing string `json:"standing"`
}

// EstateStageResultError means the native call succeeded but its result
// could not be decoded. For a commit, check ID in the original journal
// before taking further action. This error does not start another call.
type EstateStageResultError struct {
	ID        string
	Operation string
	err       error
}

func (err *EstateStageResultError) Error() string {
	return fmt.Sprintf("cannot decode estate stage %s result for %q: %v", err.Operation, err.ID, err.err)
}

func (err *EstateStageResultError) Unwrap() error { return err.err }

func decodeEstateStagePreview(id string, body []byte, nativeErr error) (EstateStagePreview, error) {
	if nativeErr != nil {
		return EstateStagePreview{}, nativeErr
	}
	var result EstateStagePreview
	err := json.Unmarshal(body, &result)
	if err == nil && (result.Guarantee.Kind == "" || result.Participants == nil) {
		err = errors.New("missing guarantee or participants")
	}
	if err != nil {
		return EstateStagePreview{}, &EstateStageResultError{ID: id, Operation: "preview", err: err}
	}
	return result, nil
}

func decodeEstateStageCommit(id string, body []byte, nativeErr error) ([]EstateParticipantOutcome, error) {
	if nativeErr != nil {
		return nil, nativeErr
	}
	var result []struct {
		EstateParticipantOutcome
		Committed *bool `json:"committed"`
	}
	if err := json.Unmarshal(body, &result); err != nil {
		return nil, &EstateStageResultError{ID: id, Operation: "commit", err: err}
	}
	if result == nil {
		return nil, &EstateStageResultError{ID: id, Operation: "commit", err: errors.New("missing outcomes")}
	}
	outcomes := make([]EstateParticipantOutcome, len(result))
	for index, item := range result {
		if item.Name == "" || item.Run == "" || item.Committed == nil {
			return nil, &EstateStageResultError{ID: id, Operation: "commit", err: errors.New("missing participant, run or commit flag")}
		}
		item.EstateParticipantOutcome.Committed = *item.Committed
		outcomes[index] = item.EstateParticipantOutcome
	}
	return outcomes, nil
}
