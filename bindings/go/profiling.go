// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/hex"
	"encoding/json"
	"errors"
	"sort"
	"unicode/utf8"
)

// EventTiming holds optional counts and CPU cycles for one event and priority.
type EventTiming struct {
	Event      string  `json:"event"`
	Priority   *uint64 `json:"priority,string"`
	Executions *uint64 `json:"executions,string"`
	Failures   *uint64 `json:"failures,string"`
	Aborts     *uint64 `json:"aborts,string"`
	MinCycles  *uint64 `json:"min_cycles,string"`
	AvgCycles  *uint64 `json:"avg_cycles,string"`
	MaxCycles  *uint64 `json:"max_cycles,string"`
}

// RuleTiming holds the counters in a saved rule stats response.
type RuleTiming struct {
	Path       string        `json:"path"`
	Generation *uint64       `json:"generation,string"`
	Events     []EventTiming `json:"events"`
	Warning    *string       `json:"warning"`
}

// DeviceIdentity names the local member and its running software.
type DeviceIdentity struct {
	Member  string `json:"member"`
	Version string `json:"version"`
	Build   string `json:"build"`
}

// TimingSample binds the counters to the appliance verified around the read.
type TimingSample struct {
	Device DeviceIdentity `json:"device"`
	Timing RuleTiming     `json:"timing"`
}

// SampleTiming reads counters through the rule's iControl REST adaptor.
func (rule Rule) SampleTiming(ctx context.Context) (TimingSample, error) {
	input := struct {
		Driver ReadDriver `json:"driver"`
		Rule   string     `json:"rule"`
	}{rule.adaptor.driver, rule.id.Name}
	var result TimingSample
	err := rule.adaptor.client.Invoke(ctx, "profile_timing_sample", input, &result)
	return result, err
}

// ParseRuleTiming reads saved JSON without opening a connection.
// Pass the original document to preserve full 64-bit counts.
func (client Client) ParseRuleTiming(ctx context.Context, rule string, document []byte) (RuleTiming, error) {
	if !utf8.Valid(document) {
		return RuleTiming{}, errors.New("rule timing document must be UTF-8")
	}
	input := struct {
		Rule     string `json:"rule"`
		Document string `json:"document"`
	}{rule, string(document)}
	var result RuleTiming
	err := client.Invoke(ctx, "profile_timing_decode", input, &result)
	return result, err
}

// ReplayInput selects an event and supplies captured profiler records.
type ReplayInput struct {
	VirtualPath string `json:"virtual_path"`
	Rule        string `json:"rule"`
	Event       string `json:"event"`
	Records     string `json:"records"`
	NewestFirst bool   `json:"newest_first,omitempty"`
}

// Frame describes an event, rule, VM or command occurrence.
type Frame string

const (
	EventFrame     Frame = "event"
	RuleFrame      Frame = "rule"
	RuleVMFrame    Frame = "rule_vm"
	CommandFrame   Frame = "command"
	CommandVMFrame Frame = "command_vm"
)

// Occurrence describes a frame. Raw times are ordering evidence.
type Occurrence struct {
	Frame        Frame   `json:"frame"`
	Subject      string  `json:"subject"`
	Parent       *int    `json:"parent"`
	FirstLine    int     `json:"first_line"`
	LastLine     *int    `json:"last_line"`
	FirstRawTime uint64  `json:"first_raw_time,string"`
	LastRawTime  *uint64 `json:"last_raw_time,string"`
	Flow         string  `json:"flow"`
	TMM          string  `json:"tmm"`
}

// OpcodeOccurrence is an observed opcode in its parent frame.
type OpcodeOccurrence struct {
	Opcode string `json:"opcode"`
	Parent int    `json:"parent"`
	Line   int    `json:"line"`
}

// StackCount counts complete occurrences of a stack.
type StackCount struct {
	Stack []string `json:"stack"`
	Count uint64   `json:"count,string"`
}

// Replay contains matched frames, counts and capture diagnostics.
type Replay struct {
	Frames              []Occurrence       `json:"frames"`
	Instructions        []OpcodeOccurrence `json:"instructions"`
	CommandStacks       []StackCount       `json:"command_stacks"`
	OpcodeStacks        []StackCount       `json:"opcode_stacks"`
	MalformedLines      []int              `json:"malformed_lines"`
	IncompleteEvents    int                `json:"incomplete_events"`
	UnattributedRecords int                `json:"unattributed_records"`
	CaptureNotices      []int              `json:"capture_notices"`
}

// ReplayProfile interprets captured records within a requested event scope.
func (client Client) ReplayProfile(ctx context.Context, input ReplayInput) (Replay, error) {
	var result Replay
	err := client.Invoke(ctx, "profile_replay", input, &result)
	return result, err
}

// BytecodeRecord links captured bytecode to the Tcl source and its command map.
type BytecodeRecord struct {
	CodeHex           string   `json:"code_hex"`
	SourceHex         string   `json:"source_hex"`
	CommandCount      int      `json:"command_count"`
	LiteralHex        []string `json:"literal_hex"`
	CommandMapHex     string   `json:"command_map_hex"`
	CommandMapOffsets [4]int   `json:"command_map_offsets"`
}

// Bytecode contains the captured instruction stream and command map as bytes.
type Bytecode struct {
	Code              []byte
	Source            []byte
	CommandCount      int
	Literals          [][]byte
	CommandMap        []byte
	CommandMapOffsets [4]int
}

// Disassemble reads native byte slices and maps the opcodes to source ranges.
func (client Client) Disassemble(ctx context.Context, bytecode Bytecode) (Disassembly, error) {
	record := BytecodeRecord{
		CodeHex: hex.EncodeToString(bytecode.Code), SourceHex: hex.EncodeToString(bytecode.Source),
		CommandCount: bytecode.CommandCount, CommandMapHex: hex.EncodeToString(bytecode.CommandMap),
		CommandMapOffsets: bytecode.CommandMapOffsets,
	}
	if bytecode.Literals != nil {
		record.LiteralHex = make([]string, len(bytecode.Literals))
		for i, literal := range bytecode.Literals {
			record.LiteralHex[i] = hex.EncodeToString(literal)
		}
	}
	return client.DisassembleProfile(ctx, record)
}

// OperandKind is a signed or unsigned one-byte or four-byte operand.
type OperandKind string

const (
	Int1Operand  OperandKind = "int1"
	Int4Operand  OperandKind = "int4"
	Uint1Operand OperandKind = "uint1"
	Uint4Operand OperandKind = "uint4"
)

// Operand preserves the width and signedness alongside the decoded value.
type Operand struct {
	Kind  OperandKind `json:"kind"`
	Value int64       `json:"value"`
}

// SourceRange is the instruction's mapped Tcl source span.
type SourceRange struct {
	StartByte int `json:"start_byte"`
	EndByte   int `json:"end_byte"`
	StartLine int `json:"start_line"`
	EndLine   int `json:"end_line"`
}

// Instruction is one disassembled opcode and its optional source and targets.
type Instruction struct {
	PC            int          `json:"pc"`
	Opcode        uint8        `json:"opcode"`
	Mnemonic      string       `json:"mnemonic"`
	OperandHex    string       `json:"operand_hex"`
	Operands      []Operand    `json:"operands"`
	LiteralIndex  *int         `json:"literal_index"`
	TargetPC      *int         `json:"target_pc"`
	FallthroughPC *int         `json:"fallthrough_pc"`
	Source        *SourceRange `json:"source"`
	Executions    *uint64      `json:"executions,string"`
}

// BasicBlock spans one group of instructions in the control-flow graph.
type BasicBlock struct {
	StartPC int `json:"start_pc"`
	EndPC   int `json:"end_pc"`
}

// EdgeKind describes why control flows between two blocks.
type EdgeKind string

const (
	TakenEdge       EdgeKind = "taken"
	FallthroughEdge EdgeKind = "fallthrough"
	GotoEdge        EdgeKind = "goto"
)

// FlowEdge links two branch addresses.
type FlowEdge struct {
	FromPC int      `json:"from_pc"`
	ToPC   int      `json:"to_pc"`
	Kind   EdgeKind `json:"kind"`
	Lane   int      `json:"lane"`
}

// ControlFlow contains the basic blocks and their edges.
type ControlFlow struct {
	Blocks []BasicBlock `json:"blocks"`
	Edges  []FlowEdge   `json:"edges"`
}

// Disassembly provides a source-mapped instruction listing and control flow.
type Disassembly struct {
	Build               string        `json:"build"`
	HandlerSource       string        `json:"handler_source"`
	HandlerSourceSHA256 string        `json:"handler_source_sha256"`
	LiteralHex          []string      `json:"literal_hex"`
	Instructions        []Instruction `json:"instructions"`
	ControlFlow         ControlFlow   `json:"control_flow"`
}

// DisassembleProfile decodes a captured bytecode record.
func (client Client) DisassembleProfile(ctx context.Context, bytecode BytecodeRecord) (Disassembly, error) {
	var result Disassembly
	record, err := json.Marshal(bytecode)
	if err != nil {
		return result, err
	}
	err = client.Invoke(ctx, "profile_disassemble", string(record), &result)
	return result, err
}

// InstructionAt looks up an opcode by its bytecode address.
func (disassembly Disassembly) InstructionAt(pc int) (Instruction, bool) {
	i := sort.Search(len(disassembly.Instructions), func(i int) bool {
		return disassembly.Instructions[i].PC >= pc
	})
	if i >= len(disassembly.Instructions) || disassembly.Instructions[i].PC != pc {
		return Instruction{}, false
	}
	return disassembly.Instructions[i], true
}

// Target follows a decoded branch to its instruction.
func (disassembly Disassembly) Target(instruction Instruction) (Instruction, bool) {
	if instruction.TargetPC == nil {
		return Instruction{}, false
	}
	return disassembly.InstructionAt(*instruction.TargetPC)
}
