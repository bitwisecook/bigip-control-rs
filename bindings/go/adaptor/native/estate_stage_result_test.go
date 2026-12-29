// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

import (
	"context"
	"encoding/json"
	"errors"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
)

func TestTypedEstateStagePreview(t *testing.T) {
	body := []byte(`{
		"guarantee":{"kind":"mixed-versions","order":["east-a","west-a"]},
		"approval":"reviewed-approval",
		"config_sync":{"east-a":{"expected":{"originator":"device-a","id":9},"peers":{},"converged":false}},
		"participants":[
			{"name":"east-a","preview":{
				"differences":[{"key":{"kind":"ltm/pool/members","name":"/P/web:443","parent":{"kind":"ltm/pool","name":"/P/checkout"}},
					"path":["ratio"],"before":1,"edit":{"op":"set","value":2},"classification":"managed_change","baseline":9007199254740993}],
				"units":[{"key":{"kind":"ltm/pool","name":"/P/checkout","parent":null},"route":"route:ltm-pool-member:1",
					"driver":"rest","guarantee":"atomic-fenced","needs":[["ltm/pool","set-member-field","route:ltm-pool-member:1"]]}],
				"blockers":[],"irreversible":[],"in_place":[],"groups":[]}},
			{"name":"west-a","preview":{"differences":[],"units":[],"blockers":["bigip.qualify.capability"],"irreversible":[],"in_place":[],"groups":[]}}
		]
	}`)
	preview, err := decodeEstateStagePreview("checkout", body, nil)
	if err != nil {
		t.Fatal(err)
	}
	if preview.Guarantee.Kind != EstateMixedVersions || preview.Guarantee.Order[1] != "west-a" ||
		preview.Approval != "reviewed-approval" || preview.ConfigSync["east-a"].Expected.ID != 9 ||
		len(preview.Participants) != 2 || preview.Participants[0].Name != "east-a" ||
		preview.Participants[1].Preview.Blockers[0] != "bigip.qualify.capability" {
		t.Fatalf("stage evidence changed: %+v", preview)
	}
	plan := preview.Participants[0].Preview
	diff, unit := plan.Differences[0], plan.Units[0]
	if diff.Key.Parent == nil || *diff.Key.Parent.Name != "/P/checkout" ||
		diff.Baseline == nil || *diff.Baseline != 9007199254740993 ||
		diff.Edit.Operation != "set" || string(diff.Edit.Value) != "2" ||
		unit.Driver != "rest" || unit.Needs[0][1] != "set-member-field" {
		t.Fatalf("plan evidence changed: %+v %+v", diff, unit)
	}
	for kind, expected := range map[string]EstateGuaranteeKind{
		"atomic-for-traffic": EstateAtomicForTraffic, "future-guarantee": "future-guarantee",
	} {
		body := []byte(`{"guarantee":{"kind":"` + kind + `","paths":["checkout"]},"participants":[]}`)
		preview, err := decodeEstateStagePreview("checkout", body, nil)
		if err != nil || preview.Guarantee.Kind != expected || preview.Guarantee.Paths[0] != "checkout" {
			t.Fatalf("guarantee %+v: %v", preview.Guarantee, err)
		}
	}
}

func TestTypedEstateStageCommitKeepsRunAndAudit(t *testing.T) {
	body := []byte(`[
		{"name":"east-a","run":"east-run","committed":true,"attempt":"east-1","audit":{
			"key":{"kind":"ltm/pool","name":"/P/checkout","parent":null},"attempt":"east-1","verdict":"committed",
			"source":"readback","revision":9007199254740993,"fence_generation":9,
			"fields":[{"path":"ratio","baseline":"1","after":"2","current":"2","standing":"after"}]}},
		{"name":"west-a","run":"west-run","committed":false,"attempt":null,"audit":null}
	]`)
	outcomes, err := decodeEstateStageCommit("checkout", body, nil)
	if err != nil || len(outcomes) != 2 {
		t.Fatalf("outcomes %+v: %v", outcomes, err)
	}
	east, west := outcomes[0], outcomes[1]
	if east.Run != "east-run" || !east.Committed || east.Attempt == nil || *east.Attempt != "east-1" ||
		east.Audit == nil || east.Audit.Verdict != AuditCommitted || *east.Audit.FenceGeneration != 9 ||
		*east.Audit.Revision != 9007199254740993 || east.Audit.Fields[0].Current != "2" ||
		west.Run != "west-run" || west.Committed || west.Attempt != nil || west.Audit != nil {
		t.Fatalf("outcome evidence changed: %+v", outcomes)
	}
}

func TestTypedEstateStageNativeErrorsAndMalformedResults(t *testing.T) {
	partial := wire.Failure([]byte(`{"kind":"partial","code":"bigip.estate.partial","class":"refused","message":"participant refused","outcomes":[["east-a",null],["west-a",{"code":"fixture.refused","class":"refused","message":"blocked"}]]}`))
	var partialError *bigip.PartialError
	if !errors.As(partial, &partialError) || !errors.Is(partial, bigip.ErrPartial) ||
		len(partialError.Outcomes()) != 2 || partialError.Outcomes()[0].Err != nil ||
		partialError.Outcomes()[1].Err == nil {
		t.Fatalf("partial fixture must use the native error decoder: %T %v", partial, partial)
	}
	wait := &WaitError{Run: "checkout", Delivery: "maybe-delivered", err: context.Canceled}
	for _, nativeErr := range []error{partial, wait} {
		if result, got := decodeEstateStageCommit("checkout", nil, nativeErr); result != nil || got != nativeErr {
			t.Fatalf("native outcome changed: %+v %v", result, got)
		}
		if _, got := decodeEstateStagePreview("checkout", nil, nativeErr); got != nativeErr {
			t.Fatalf("native preview error changed: %v", got)
		}
	}
	if _, got := decodeEstateStageCommit("checkout", nil, wait); !errors.Is(got, context.Canceled) {
		t.Fatalf("cancellation lost its cause: %v", got)
	}
	for _, body := range []string{"{", "null", `[{"name":"east","run":"east-run"}]`} {
		result, err := decodeEstateStageCommit("checkout", []byte(body), nil)
		var malformed *EstateStageResultError
		if result != nil || !errors.As(err, &malformed) || malformed.ID != "checkout" || malformed.Operation != "commit" {
			t.Fatalf("cannot identify uncertain stage from %q: %+v %v", body, result, err)
		}
		if body == "{" {
			var syntax *json.SyntaxError
			if !errors.As(err, &syntax) {
				t.Fatalf("lost decode cause: %v", err)
			}
		}
	}
}
