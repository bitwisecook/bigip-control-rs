// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"cmp"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

type rolloutPathRecord struct {
	Device   string `json:"device_id"`
	Listener string `json:"virtual_server"`
	Selector string `json:"selector"`
}

const rolloutName = "checkout.fixture.example"

func rolloutPath(t *testing.T, recorded rolloutPathRecord) native.TLSServingPath {
	t.Helper()
	listener, err := model.ParseObjectPath(recorded.Listener)
	if err != nil {
		t.Fatal(err)
	}
	path := native.TLSServingPath{Member: recorded.Device, Listener: listener}
	switch recorded.Selector {
	case "sni":
		path.Selector, path.ServerName = native.TLSSelectorSNI, rolloutName
	case "no-sni":
		path.Selector = native.TLSSelectorDefaultProfile
	case "irule":
		path.Selector, path.ServerName, path.SelectorObject =
			native.TLSSelectorIRule, rolloutName, "/Common/fixture"
	default:
		t.Fatalf("unknown recorded selector %q", recorded.Selector)
	}
	return path
}

type rolloutStageRecord struct {
	Complete bool `json:"complete"`
	Coverage struct {
		Revision   string              `json:"inventory_revision"`
		Mismatched []rolloutPathRecord `json:"mismatched"`
	} `json:"coverage"`
	Proofs []struct {
		Path       rolloutPathRecord `json:"selector"`
		Configured string            `json:"configured_serial"`
		Served     string            `json:"served_serial"`
		ObservedAt uint64            `json:"observed_at"`
	} `json:"proofs"`
}

func rolloutDigest(value string) string {
	digest := sha256.Sum256([]byte(value))
	return hex.EncodeToString(digest[:])
}

func rolloutLeaf(serial string) native.TLSLeafIdentity {
	// The recorded rollout contains serials. Fill the unrecorded fingerprints
	// with deterministic fixture values and retain wrong-leaf behaviour.
	return native.TLSLeafIdentity{Serial: serial, SHA256: rolloutDigest(serial)}
}

func TestTLSRolloutReplaysOffsiteEvidence(t *testing.T) {
	fixtures := cmp.Or(os.Getenv("BIGIP_FIXTURES"), "../../../../fixtures")
	for _, name := range []string{"fleet-renewal-evidence.json", "fleet-default-sni-evidence.json"} {
		t.Run(name, func(t *testing.T) {
			body, err := os.ReadFile(filepath.Join(fixtures, "tls", name))
			if err != nil {
				t.Fatal(err)
			}
			var record struct {
				Serial     string              `json:"replacement_serial"`
				Selections []rolloutPathRecord `json:"initial_selectors"`
				Held       rolloutStageRecord  `json:"held"`
				Verified   rolloutStageRecord  `json:"verified"`
			}
			if err := json.Unmarshal(body, &record); err != nil {
				t.Fatal(err)
			}
			trust := rolloutDigest("fixture trust policy")
			request := native.TLSRollout{
				Generation: record.Serial, ExpectedLeaf: rolloutLeaf(record.Serial),
				ScopeRevision:  strings.TrimPrefix(record.Held.Coverage.Revision, "scope-v1:"),
				MaxEvidenceAge: 120,
			}
			for _, row := range record.Held.Proofs {
				if request.EvidenceNotBefore == 0 || row.ObservedAt < request.EvidenceNotBefore {
					request.EvidenceNotBefore = row.ObservedAt
				}
			}
			for _, row := range record.Verified.Proofs {
				request.LeafExpiresAt = max(request.LeafExpiresAt, row.ObservedAt+1)
			}
			for _, row := range record.Selections {
				request.Required = append(request.Required, native.TLSRequiredSelection{
					Path: rolloutPath(t, row), SelectorDigest: rolloutDigest(row.Selector),
					VerificationName: rolloutName, TrustRevision: trust,
				})
			}
			for _, stage := range []rolloutStageRecord{record.Held, record.Verified} {
				var now uint64
				inventory := native.TLSConfiguredInventory{
					ScopeRevision: strings.TrimPrefix(stage.Coverage.Revision, "scope-v1:"), Complete: true,
				}
				var proofs []native.TLSHandshakeProof
				for _, row := range stage.Proofs {
					now = max(now, row.ObservedAt)
					path, selector := rolloutPath(t, row.Path), rolloutDigest(row.Path.Selector)
					configured, served := rolloutLeaf(row.Configured), rolloutLeaf(row.Served)
					inventory.Selections = append(inventory.Selections, native.TLSConfiguredSelection{
						Path: path, ObservedAt: row.ObservedAt, SelectorDigest: selector, Leaf: &configured,
					})
					proofs = append(proofs, native.TLSHandshakeProof{
						Generation: request.Generation, ScopeRevision: inventory.ScopeRevision,
						Path: path, ServingMember: path.Member, ObservedAt: row.ObservedAt,
						FreshHandshake: true, Leaf: &served, SelectorDigest: selector,
						ChainVerified: true, TrustRevision: trust, VerifiedName: rolloutName,
					})
				}
				report, err := native.VerifyTLSRollout(request, inventory, proofs, now)
				if err != nil {
					t.Fatal(err)
				}
				if report.Complete != stage.Complete || len(report.ScopeHolds) != 0 ||
					report.Generation != request.Generation || report.EvaluatedAt != now ||
					report.ReviewedScopeRevision != request.ScopeRevision || report.ObservedScopeRevision != inventory.ScopeRevision ||
					len(report.Selections) != len(request.Required) {
					t.Fatalf("unexpected rollout report: %+v", report)
				}
				mismatch := map[native.TLSServingPath]bool{}
				for _, row := range stage.Coverage.Mismatched {
					mismatch[rolloutPath(t, row)] = true
				}
				for i, row := range report.Selections {
					status := native.TLSSelectionVerified
					if mismatch[row.Path] {
						status = native.TLSSelectionWrongServedLeaf
					}
					if row.Path != request.Required[i].Path || row.Status != status {
						t.Fatalf("unexpected selection %d: %+v", i, row)
					}
				}
			}
		})
	}
}

func TestTLSRolloutDistinguishesHoldFromInvalidInput(t *testing.T) {
	const now = uint64(9007199254740993)
	revision, selector, trust := rolloutDigest("scope"), rolloutDigest("policy"), rolloutDigest("ca")
	path := native.TLSServingPath{
		Member: "lab1", Listener: "/Common/site", Selector: native.TLSSelectorDefaultProfile,
	}
	leaf := rolloutLeaf("abcd")
	request := native.TLSRollout{
		Generation: "renewal", ScopeRevision: revision, ExpectedLeaf: leaf,
		EvidenceNotBefore: now - 1, LeafExpiresAt: now + 1, MaxEvidenceAge: 2,
		Required: []native.TLSRequiredSelection{{
			Path: path, SelectorDigest: selector, VerificationName: rolloutName, TrustRevision: trust,
		}},
	}
	inventory := native.TLSConfiguredInventory{
		ScopeRevision: revision,
		Selections:    []native.TLSConfiguredSelection{{Path: path, ObservedAt: now, SelectorDigest: selector, Leaf: &leaf}},
	}
	report, err := native.VerifyTLSRollout(request, inventory, nil, now)
	if err != nil {
		t.Fatal(err)
	}
	if report.Complete || report.EvaluatedAt != now || len(report.ScopeHolds) != 1 ||
		report.ScopeHolds[0] != native.TLSScopeIncompleteInventory || len(report.Selections) != 1 ||
		report.Selections[0].Status != native.TLSSelectionMissingHandshake || report.Selections[0].Path != path {
		t.Fatalf("unexpected held rollout: %+v", report)
	}
	request.ScopeRevision = "malformed"
	_, err = native.VerifyTLSRollout(request, inventory, nil, now)
	expectCode(t, err, "bigip.c.argument")
	request.ScopeRevision = revision
	request.Generation = "renewal\x00ignored"
	_, err = native.VerifyTLSRollout(request, inventory, nil, now)
	expectCode(t, err, "bigip.go.argument")
}
