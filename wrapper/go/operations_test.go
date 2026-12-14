// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"bytes"
	"context"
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

	var input EstateInput
	if err := json.Unmarshal(read("docs/design/f5/examples/checkout-estate.json"), &input); err != nil {
		t.Fatal(err)
	}
	steps, err := client.PreviewEstate(ctx, input)
	if err != nil || len(steps) == 0 || steps[len(steps)-1].ID.Kind != WideIPKind {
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
}
