// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

var (
	_ [TLSSelectorSNI]struct{}            = [C.BIGIP_TLS_SELECTOR_SNI]struct{}{}
	_ [TLSSelectorDefaultProfile]struct{} = [C.BIGIP_TLS_SELECTOR_DEFAULT_PROFILE]struct{}{}
	_ [TLSSelectorIRule]struct{}          = [C.BIGIP_TLS_SELECTOR_IRULE]struct{}{}
	_ [TLSSelectorLTMPolicy]struct{}      = [C.BIGIP_TLS_SELECTOR_LTM_POLICY]struct{}{}

	_ [TLSScopeEmpty]struct{}               = [C.BIGIP_TLS_SCOPE_EMPTY]struct{}{}
	_ [TLSScopeInvalid]struct{}             = [C.BIGIP_TLS_SCOPE_INVALID]struct{}{}
	_ [TLSScopeOutsideValidity]struct{}     = [C.BIGIP_TLS_SCOPE_OUTSIDE_VALIDITY]struct{}{}
	_ [TLSScopeIncompleteInventory]struct{} = [C.BIGIP_TLS_SCOPE_INCOMPLETE_INVENTORY]struct{}{}
	_ [TLSScopeRevisionChanged]struct{}     = [C.BIGIP_TLS_SCOPE_REVISION_CHANGED]struct{}{}
	_ [TLSScopeUnexpectedSelection]struct{} = [C.BIGIP_TLS_SCOPE_UNEXPECTED_SELECTION]struct{}{}

	_ [TLSSelectionAbsentConfiguration]struct{}    = [C.BIGIP_TLS_SELECTION_ABSENT_CONFIGURATION]struct{}{}
	_ [TLSSelectionAmbiguousConfiguration]struct{} = [C.BIGIP_TLS_SELECTION_AMBIGUOUS_CONFIGURATION]struct{}{}
	_ [TLSSelectionStaleConfiguration]struct{}     = [C.BIGIP_TLS_SELECTION_STALE_CONFIGURATION]struct{}{}
	_ [TLSSelectionUnverifiedSelector]struct{}     = [C.BIGIP_TLS_SELECTION_UNVERIFIED_SELECTOR]struct{}{}
	_ [TLSSelectionChangedSelector]struct{}        = [C.BIGIP_TLS_SELECTION_CHANGED_SELECTOR]struct{}{}
	_ [TLSSelectionUnknownConfiguredLeaf]struct{}  = [C.BIGIP_TLS_SELECTION_UNKNOWN_CONFIGURED_LEAF]struct{}{}
	_ [TLSSelectionWrongConfiguredLeaf]struct{}    = [C.BIGIP_TLS_SELECTION_WRONG_CONFIGURED_LEAF]struct{}{}
	_ [TLSSelectionMissingHandshake]struct{}       = [C.BIGIP_TLS_SELECTION_MISSING_HANDSHAKE]struct{}{}
	_ [TLSSelectionUnboundHandshake]struct{}       = [C.BIGIP_TLS_SELECTION_UNBOUND_HANDSHAKE]struct{}{}
	_ [TLSSelectionStaleHandshake]struct{}         = [C.BIGIP_TLS_SELECTION_STALE_HANDSHAKE]struct{}{}
	_ [TLSSelectionAmbiguousHandshake]struct{}     = [C.BIGIP_TLS_SELECTION_AMBIGUOUS_HANDSHAKE]struct{}{}
	_ [TLSSelectionHandshakeNotFresh]struct{}      = [C.BIGIP_TLS_SELECTION_HANDSHAKE_NOT_FRESH]struct{}{}
	_ [TLSSelectionUnverifiedMember]struct{}       = [C.BIGIP_TLS_SELECTION_UNVERIFIED_MEMBER]struct{}{}
	_ [TLSSelectionUnverifiedTrust]struct{}        = [C.BIGIP_TLS_SELECTION_UNVERIFIED_TRUST]struct{}{}
	_ [TLSSelectionUnknownServedLeaf]struct{}      = [C.BIGIP_TLS_SELECTION_UNKNOWN_SERVED_LEAF]struct{}{}
	_ [TLSSelectionWrongServedLeaf]struct{}        = [C.BIGIP_TLS_SELECTION_WRONG_SERVED_LEAF]struct{}{}
	_ [TLSSelectionVerified]struct{}               = [C.BIGIP_TLS_SELECTION_VERIFIED]struct{}{}
)

// VerifyTLSRollout reconciles independently supplied configuration and TLS
// handshake evidence in process. A held rollout returns a valid result with
// Complete false. Malformed input returns a typed error.
func VerifyTLSRollout(request TLSRollout, inventory TLSConfiguredInventory, proofs []TLSHandshakeProof, now uint64) (TLSRolloutVerification, error) {
	if err := checkABI(); err != nil {
		return TLSRolloutVerification{}, err
	}
	var args memory
	defer args.release()

	approval := args.tlsRollout(request)

	configured := cRolloutRecords[C.bigip_tls_configured_selection](&args, len(inventory.Selections))
	for i, row := range inventory.Selections {
		configured[i] = C.bigip_tls_configured_selection{
			path: args.tlsServingPath(row.Path), observed_at: C.uint64_t(row.ObservedAt),
			selector_digest: args.optional(row.SelectorDigest, "selector digest"),
			leaf:            args.optionalTLSLeaf(row.Leaf),
		}
	}
	observed := C.bigip_tls_configured_inventory{
		scope_revision: args.text(inventory.ScopeRevision, "observed scope revision"),
		complete:       C.bool(inventory.Complete),
		selections:     unsafe.SliceData(configured), selection_count: C.size_t(len(configured)),
	}

	handshakes := cRolloutRecords[C.bigip_tls_handshake_proof](&args, len(proofs))
	for i, proof := range proofs {
		handshakes[i] = C.bigip_tls_handshake_proof{
			generation:     args.text(proof.Generation, "handshake generation"),
			scope_revision: args.text(proof.ScopeRevision, "handshake scope revision"),
			path:           args.tlsServingPath(proof.Path),
			serving_member: args.optional(proof.ServingMember, "serving member"),
			observed_at:    C.uint64_t(proof.ObservedAt), fresh_handshake: C.bool(proof.FreshHandshake),
			leaf:            args.optionalTLSLeaf(proof.Leaf),
			selector_digest: args.optional(proof.SelectorDigest, "selector digest"),
			chain_verified:  C.bool(proof.ChainVerified),
			trust_revision:  args.optional(proof.TrustRevision, "trust revision"),
			verified_name:   args.optional(proof.VerifiedName, "verified name"),
		}
	}
	if args.err != nil {
		return TLSRolloutVerification{}, args.err
	}
	var report *C.bigip_tls_rollout_report
	var problem *C.bigip_error
	if C.bigip_tls_verify_rollout(&approval, &observed, unsafe.SliceData(handshakes),
		C.size_t(len(handshakes)), C.uint64_t(now), &report, &problem) != C.BIGIP_SUCCEEDED {
		return TLSRolloutVerification{}, failure(problem)
	}
	defer C.bigip_tls_rollout_free(report)
	return copyTLSRollout(report)
}

func (args *memory) tlsRollout(request TLSRollout) C.bigip_tls_rollout_request {
	required := cRolloutRecords[C.bigip_tls_required_selection](args, len(request.Required))
	for i, row := range request.Required {
		required[i] = C.bigip_tls_required_selection{
			path:              args.tlsServingPath(row.Path),
			selector_digest:   args.text(row.SelectorDigest, "selector digest"),
			verification_name: args.text(row.VerificationName, "verification name"),
			trust_revision:    args.text(row.TrustRevision, "trust revision"),
		}
	}
	return C.bigip_tls_rollout_request{
		generation:          args.text(request.Generation, "rollout generation"),
		scope_revision:      args.text(request.ScopeRevision, "reviewed scope revision"),
		expected_leaf:       args.tlsLeaf(request.ExpectedLeaf),
		evidence_not_before: C.uint64_t(request.EvidenceNotBefore),
		leaf_expires_at:     C.uint64_t(request.LeafExpiresAt),
		max_evidence_age:    C.uint64_t(request.MaxEvidenceAge),
		required:            unsafe.SliceData(required), required_count: C.size_t(len(required)),
	}

}

func cRolloutRecords[T any](args *memory, count int) []T {
	if count == 0 {
		return nil
	}
	var value T
	ptr := args.alloc(uintptr(count) * unsafe.Sizeof(value))
	return unsafe.Slice((*T)(ptr), count)
}

func (args *memory) tlsServingPath(path TLSServingPath) C.bigip_tls_serving_path {
	return C.bigip_tls_serving_path{
		member:          args.text(path.Member, "physical member"),
		listener:        args.text(string(path.Listener), "listener path"),
		selector:        C.uint32_t(path.Selector),
		selector_object: args.optional(string(path.SelectorObject), "selector object"),
		server_name:     args.optional(path.ServerName, "server name"),
	}
}

func (args *memory) tlsLeaf(leaf TLSLeafIdentity) C.bigip_tls_rollout_leaf {
	return C.bigip_tls_rollout_leaf{
		serial: args.text(leaf.Serial, "certificate serial"),
		sha256: args.text(leaf.SHA256, "leaf fingerprint"),
	}
}

func (args *memory) optionalTLSLeaf(leaf *TLSLeafIdentity) *C.bigip_tls_rollout_leaf {
	if leaf == nil {
		return nil
	}
	ptr := (*C.bigip_tls_rollout_leaf)(args.alloc(C.sizeof_bigip_tls_rollout_leaf))
	*ptr = args.tlsLeaf(*leaf)
	return ptr
}

func copyTLSRollout(report *C.bigip_tls_rollout_report) (TLSRolloutVerification, error) {
	var summary C.bigip_tls_rollout_summary
	if !C.bigip_tls_rollout_get_summary(report, &summary) {
		return TLSRolloutVerification{}, tlsRolloutReportError("summary")
	}
	result := TLSRolloutVerification{
		Generation:            goText(summary.generation),
		ReviewedScopeRevision: goText(summary.reviewed_scope_revision),
		ObservedScopeRevision: goText(summary.observed_scope_revision),
		EvaluatedAt:           uint64(summary.evaluated_at), Complete: bool(summary.complete),
		ScopeHolds: make([]TLSScopeHold, int(C.bigip_tls_rollout_hold_count(report))),
		Selections: make([]TLSSelectionVerification, int(C.bigip_tls_rollout_selection_count(report))),
	}
	for i := range result.ScopeHolds {
		result.ScopeHolds[i] = TLSScopeHold(C.bigip_tls_rollout_hold_at(report, C.size_t(i)))
	}
	for i := range result.Selections {
		var row C.bigip_tls_selection_verification
		if !C.bigip_tls_rollout_selection_at(report, C.size_t(i), &row) {
			return TLSRolloutVerification{}, tlsRolloutReportError("selection")
		}
		result.Selections[i] = TLSSelectionVerification{
			Path:   copyTLSServingPath(row.path),
			Status: TLSSelectionStatus(row.status),
		}
	}
	return result, nil
}

func copyTLSServingPath(path C.bigip_tls_serving_path) TLSServingPath {
	return TLSServingPath{
		Member: goText(path.member), Listener: model.ObjectPath(goText(path.listener)),
		Selector: TLSSelector(path.selector), SelectorObject: model.ObjectPath(goText(path.selector_object)),
		ServerName: goText(path.server_name),
	}
}

func tlsRolloutReportError(part string) error {
	return &bigip.Error{
		Code: "bigip.go.tls-rollout-report", Class: bigip.ClassInternal,
		Message: "the native TLS rollout report did not supply its " + part,
	}
}
