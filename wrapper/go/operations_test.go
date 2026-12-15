// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"bytes"
	"context"
	"encoding/hex"
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
)

func TestProfilingCountsKeepAll64Bits(t *testing.T) {
	var result Replay
	data := []byte(`{"frames":[{"first_raw_time":"18446744073709551615","last_raw_time":null}],"command_stacks":[{"count":"18446744073709551615"}]}`)
	if err := json.Unmarshal(data, &result); err != nil {
		t.Fatal(err)
	}
	if result.Frames[0].FirstRawTime != ^uint64(0) ||
		result.Frames[0].LastRawTime != nil || result.CommandStacks[0].Count != ^uint64(0) {
		t.Fatalf("unexpected replay: %+v", result)
	}
}

func TestObjectIdentityPathRespectsAuthorityName(t *testing.T) {
	id := ObjectID{Authority: "dns", Partition: "Tenant", Kind: WideIPKind, Name: "checkout.example.test"}
	if id.Path() != "" {
		t.Fatal("an unqualified DNS name is not an object path")
	}
	id.Name = "/Common/checkout.example.test"
	if id.Path() != "" {
		t.Fatal("a name in a different partition is not an object path")
	}
	id.Name = "/Tenant/App/checkout.example.test"
	if path := id.Path(); path.Folder() != "/Tenant/App" || path.Name() != "checkout.example.test" {
		t.Fatalf("unexpected object path %q", path)
	}
}

func TestTypedOperationsWithBridge(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to replay fixtures")
	}
	read := func(path string) []byte {
		t.Helper()
		data, err := os.ReadFile(filepath.Join("..", "..", path))
		if err != nil {
			t.Fatal(err)
		}
		return data
	}
	client := Client{Executable: bridge}
	ctx := context.Background()

	policy, err := client.ParseMonitorPolicy(ctx, "/Common/tcp")
	if err != nil || policy.Mode != "all_of" || len(policy.Monitors) != 1 {
		t.Fatalf("monitor policy = %+v, %v", policy, err)
	}
	quorum, err := client.ParseMonitorPolicy(ctx, "min 1 of { /Common/Checkout/tcp /Common/https }")
	if err != nil || quorum.Mode != "at_least" || quorum.Minimum != 1 || len(quorum.Monitors) != 2 ||
		quorum.Monitors[0] != "/Common/Checkout/tcp" || quorum.Monitors[1] != "/Common/https" {
		t.Fatalf("quorum monitor policy = %+v, %v", quorum, err)
	}

	var input EstateInput
	if err := json.Unmarshal(read("docs/design/f5/examples/checkout-estate.json"), &input); err != nil {
		t.Fatal(err)
	}
	steps, err := client.PreviewEstate(ctx, input)
	if err != nil || len(steps) == 0 || steps[len(steps)-1].ID.Kind != WideIPKind ||
		steps[len(steps)-1].ID.Path().Partition() != "Common" {
		t.Fatalf("estate preview = %+v, %v", steps, err)
	}

	var release Release
	if err := json.Unmarshal(read("docs/design/f5/examples/checkout-two-site-release.json"), &release); err != nil {
		t.Fatal(err)
	}
	plan, err := client.PlanApplication(ctx, release)
	if err != nil || plan.Application != "checkout" || len(plan.Stages) != 2 || !plan.Stages[1].Promotion {
		t.Fatalf("release plan = %+v, %v", plan, err)
	}

	weights := plan.Stages[0].Allocations["east"].After
	if len(weights) != 2 || weights[1].BasisPoints != 500 || weights[1].Target.Path().Name() != "checkout-green" {
		t.Fatalf("unexpected east canary allocation: %+v", weights)
	}

	replay, err := client.ReplayProfile(ctx, ReplayInput{VirtualPath: "/Common/vs", Rule: "/Common/r", Event: "HTTP_REQUEST"})
	if err != nil || replay.Frames == nil {
		t.Fatalf("replay = %+v, %v", replay, err)
	}

	var record BytecodeRecord
	line, _, _ := bytes.Cut(read("scripts/dev/bigip-probes/results/bigip-21-follow-up/tmm-bytecode/opcode-probe.jsonl"), []byte("\n"))
	if err := json.Unmarshal(line, &record); err != nil {
		t.Fatal(err)
	}
	disassembly, err := client.DisassembleProfile(ctx, record)
	if err != nil || len(disassembly.Instructions) == 0 || len(disassembly.ControlFlow.Blocks) == 0 {
		t.Fatalf("disassembly = %+v, %v", disassembly, err)
	}
	decode := func(text string) []byte {
		t.Helper()
		value, err := hex.DecodeString(text)
		if err != nil {
			t.Fatal(err)
		}
		return value
	}
	literals := make([][]byte, len(record.LiteralHex))
	for i, value := range record.LiteralHex {
		literals[i] = decode(value)
	}
	fromBytes, err := client.Disassemble(ctx, Bytecode{
		Code: decode(record.CodeHex), Source: decode(record.SourceHex),
		CommandCount: record.CommandCount, Literals: literals,
		CommandMap: decode(record.CommandMapHex), CommandMapOffsets: record.CommandMapOffsets,
	})
	if err != nil || len(fromBytes.Instructions) != len(disassembly.Instructions) {
		t.Fatalf("native bytecode differs: %v", err)
	}
	first, found := fromBytes.InstructionAt(fromBytes.Instructions[0].PC)
	if !found || first.Mnemonic != disassembly.Instructions[0].Mnemonic {
		t.Fatal("instruction lookup did not preserve the first opcode")
	}

}

func TestEstateRehearsalAndReadOnlyDrivers(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to replay fixtures")
	}
	root, err := filepath.Abs(filepath.Join("..", "..", "docs", "design", "f5", "examples"))
	if err != nil {
		t.Fatal(err)
	}
	fixture, err := os.ReadFile(filepath.Join(root, "checkout-rehearsal.json"))
	if err != nil {
		t.Fatal(err)
	}
	var input RehearsalInput
	if err := json.Unmarshal(fixture, &input); err != nil {
		t.Fatal(err)
	}
	client := Client{Executable: bridge}
	ctx := context.Background()
	success, err := client.RehearseEstate(ctx, input)
	if err != nil || success.Mode != TransactionComplete || len(success.Writes) != 6 ||
		success.Writes[5].Object.Kind != WideIPKind {
		t.Fatalf("apply = %+v, %v", success, err)
	}

	check, err := client.CheckDeployment(ctx, FixtureBackend(input))
	if err != nil || !check.Ready || len(check.Blockers) != 0 {
		t.Fatalf("check = %+v, %v", check, err)
	}
	input.Reject = &input.Manifest.Publication
	rollback, err := client.RehearseEstate(ctx, input)
	if err != nil || rollback.Mode != TransactionRolledBack || rollback.Failure == nil ||
		len(rollback.Pending) != 0 || len(rollback.Writes) != 11 {
		t.Fatalf("rollback = %+v, %v", rollback, err)
	}
	deploy, err := client.Deploy(ctx, FixtureBackend(input))
	if err != nil || deploy.Mode != TransactionRolledBack || len(deploy.Pending) != 0 ||
		len(deploy.Writes) != len(rollback.Writes) {
		t.Fatalf("deploy = %+v, %v", deploy, err)
	}
	if rollback.Writes[5].Applied || rollback.Writes[5].Restoring {
		t.Fatalf("expected rejected publication, got %+v", rollback.Writes[5])
	}
	for i, write := range rollback.Writes[6:] {
		if !write.Restoring || write.Object != rollback.Writes[4-i].Object {
			t.Fatalf("invalid compensation order: %+v", rollback.Writes)
		}
	}
	for _, object := range rollback.Observed {
		if object.Observation.State != VersionedAbsent {
			t.Fatalf("rollback left %+v", object)
		}
	}

	input.Reject = nil
	input.RollbackAfterApply = true
	input.BlockDrain = true
	draining, err := client.RehearseEstate(ctx, input)
	if err != nil || draining.Mode != TransactionRollback || len(draining.Pending) != 6 ||
		len(draining.Writes) != 7 || !draining.Writes[6].Restoring ||
		draining.Writes[6].Object.Kind != WideIPKind {
		t.Fatalf("drain barrier = %+v, %v", draining, err)
	}

	driver := ReadDriver{Kind: ArchiveDriver, Format: "scf", Path: filepath.Join(root, "checkout.scf")}
	result, err := client.Observe(ctx, ObserveInput{Driver: driver, ID: input.Manifest.Sites[0].Listener, Fields: []string{"pool"}})
	if err != nil || result.Observation.State != Present || string(result.Observation.Value) != `{"pool":"/Common/checkout-backend"}` {
		t.Fatalf("observation = %+v, %v", result, err)
	}
	preview, err := client.PreviewEstateWithDrivers(ctx, ConnectedEstateInput{
		Manifest: input.Manifest,
		Drivers:  map[string]ReadDriver{"east": driver},
	})
	if err != nil || len(preview.Steps) != 6 || len(preview.Diagnostics) != 3 ||
		preview.Steps[5].Action != Blocked {
		t.Fatalf("connected preview = %+v, %v", preview, err)
	}
}

func TestRESTInspectRejectsMutationBeforeConnecting(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to replay fixtures")
	}
	client := Client{Executable: bridge}
	_, err := client.InspectREST(context.Background(), RESTInspection{
		Driver: ReadDriver{Kind: RESTDriver, Host: "test.invalid", Username: "reader", Password: "fixture"},
		Method: "POST",
		Route:  "/mgmt/tm/ltm/virtual",
	})
	rejection, ok := err.(*APIError)
	if !ok || rejection.Code != "invalid_request" {
		t.Fatalf("inspect POST = %v", err)
	}
}
