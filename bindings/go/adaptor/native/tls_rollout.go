// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package native

import "github.com/bitwisecook/bigip-control-rs/bindings/go/model"

// TLSSelector identifies the certificate selection mechanism.
type TLSSelector uint32

const (
	TLSSelectorSNI TLSSelector = iota + 1
	TLSSelectorDefaultProfile
	TLSSelectorIRule
	TLSSelectorLTMPolicy
)

// TLSServingPath identifies the listener and selector on a physical member.
type TLSServingPath struct {
	Member         string
	Listener       model.ObjectPath
	Selector       TLSSelector
	SelectorObject model.ObjectPath // Required for a reviewed iRule or LTM policy.
	ServerName     string           // Empty for a connection without SNI.
}

// TLSLeafIdentity is the normalised hexadecimal serial and SHA-256 leaf digest.
type TLSLeafIdentity struct {
	Serial string
	SHA256 string
}

// TLSRequiredSelection binds a reviewed path to its selector and trust policy.
// VerificationName is required even if the request sends no SNI.
type TLSRequiredSelection struct {
	Path             TLSServingPath
	SelectorDigest   string
	VerificationName string
	TrustRevision    string
}

// TLSRollout is the approved issuance and scope. Times are whole Unix seconds.
// Revisions and digests are hexadecimal SHA-256 and MaxEvidenceAge is in seconds.
type TLSRollout struct {
	Generation        string
	ScopeRevision     string
	ExpectedLeaf      TLSLeafIdentity
	EvidenceNotBefore uint64
	LeafExpiresAt     uint64
	MaxEvidenceAge    uint64
	Required          []TLSRequiredSelection
}

// TLSConfiguredSelection is independent configuration readback for one path.
type TLSConfiguredSelection struct {
	Path           TLSServingPath
	ObservedAt     uint64
	SelectorDigest string           // Empty when unknown.
	Leaf           *TLSLeafIdentity // Nil when the configured leaf is unknown.
}

// TLSConfiguredInventory is configuration readback for the scoped inventory.
type TLSConfiguredInventory struct {
	ScopeRevision string
	Complete      bool
	Selections    []TLSConfiguredSelection
}

// TLSHandshakeProof is independent observation of a connection on one path.
// Empty optional strings and a nil leaf preserve unknown evidence.
type TLSHandshakeProof struct {
	Generation     string
	ScopeRevision  string
	Path           TLSServingPath
	ServingMember  string
	ObservedAt     uint64
	FreshHandshake bool
	Leaf           *TLSLeafIdentity
	SelectorDigest string
	ChainVerified  bool
	TrustRevision  string
	VerifiedName   string
}

// TLSScopeHold explains why the fleet is held even if individual paths verify.
type TLSScopeHold uint32

const (
	TLSScopeUnknown TLSScopeHold = iota
	TLSScopeEmpty
	TLSScopeInvalid
	TLSScopeOutsideValidity
	TLSScopeIncompleteInventory
	TLSScopeRevisionChanged
	TLSScopeUnexpectedSelection
)

// TLSSelectionStatus is the verification outcome for one approved path.
type TLSSelectionStatus uint32

const (
	TLSSelectionUnknown TLSSelectionStatus = iota
	TLSSelectionAbsentConfiguration
	TLSSelectionAmbiguousConfiguration
	TLSSelectionStaleConfiguration
	TLSSelectionUnverifiedSelector
	TLSSelectionChangedSelector
	TLSSelectionUnknownConfiguredLeaf
	TLSSelectionWrongConfiguredLeaf
	TLSSelectionMissingHandshake
	TLSSelectionUnboundHandshake
	TLSSelectionStaleHandshake
	TLSSelectionAmbiguousHandshake
	TLSSelectionHandshakeNotFresh
	TLSSelectionUnverifiedMember
	TLSSelectionUnverifiedTrust
	TLSSelectionUnknownServedLeaf
	TLSSelectionWrongServedLeaf
	TLSSelectionVerified
)

// TLSSelectionVerification is the owned result for one path.
type TLSSelectionVerification struct {
	Path   TLSServingPath
	Status TLSSelectionStatus
}

// TLSRolloutVerification contains the fleet holds and per-selection results
// in the order of the reviewed scope. The result can outlive all inputs.
type TLSRolloutVerification struct {
	Generation            string
	ReviewedScopeRevision string
	ObservedScopeRevision string
	EvaluatedAt           uint64
	Complete              bool
	ScopeHolds            []TLSScopeHold
	Selections            []TLSSelectionVerification
}
