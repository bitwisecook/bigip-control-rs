// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package profile_test

import (
	"bytes"
	"context"
	"encoding/hex"
	"encoding/json"
	"os"
	"path/filepath"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

func TestProfilingCountsKeepAll64Bits(t *testing.T) {
	var result profile.Replay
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
		data, err := os.ReadFile(filepath.Join("..", "..", "..", path))
		if err != nil {
			t.Fatal(err)
		}
		return data
	}
	client := bigip.Client{Executable: bridge}
	ctx := context.Background()

	replay, err := profile.ReplayProfile(ctx, client, profile.ReplayInput{VirtualPath: "/Common/vs", Rule: "/Common/r", Event: "HTTP_REQUEST"})
	if err != nil || replay.Frames == nil {
		t.Fatalf("replay = %+v, %v", replay, err)
	}

	var record profile.BytecodeRecord
	line, _, _ := bytes.Cut(read("fixtures/profiler/opcode-probe.jsonl"), []byte("\n"))
	if err := json.Unmarshal(line, &record); err != nil {
		t.Fatal(err)
	}
	disassembly, err := profile.DisassembleProfile(ctx, client, record)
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
	fromBytes, err := profile.Disassemble(ctx, client, profile.Bytecode{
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
