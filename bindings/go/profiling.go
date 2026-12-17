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

// EventTiming holds the counters of one event and priority. Cycles are CPU
// cycles. A nil counter is one that the device did not report.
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

// RuleTiming holds the timing counters of one iRule.
type RuleTiming struct {
	Path       string        `json:"path"`
	Generation *uint64       `json:"generation,string"`
	Events     []EventTiming `json:"events"`
	Warning    *string       `json:"warning"`
}

// DeviceIdentity identifies a device and the software that it runs.
type DeviceIdentity struct {
	Member  string `json:"member"`
	Version string `json:"version"`
	Build   string `json:"build"`
}

// TimingSample is timing counters and the device that they came from.
type TimingSample struct {
	Device DeviceIdentity `json:"device"`
	Timing RuleTiming     `json:"timing"`
}

// SampleTiming reads the timing counters of the iRule. The adaptor must use the
// native REST driver. If the device changes during the read, the sample fails.
func (rule Rule) SampleTiming(ctx context.Context) (TimingSample, error) {
	input := struct {
		Driver ReadDriver `json:"driver"`
		Rule   string     `json:"rule"`
	}{rule.adaptor.settings(), rule.id.Name}
	var result TimingSample
	err := rule.adaptor.invoke(ctx, "profile_timing_sample", input, &result)
	return result, err
}

// ParseRuleTiming decodes a saved iControl REST stats reply. Give it the
// original bytes, because a JSON parser can lose digits of a 64-bit count.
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

// ReplayInput is a set of profiler records and the event to find in them. Set
// NewestFirst if the last record comes first.
type ReplayInput struct {
	VirtualPath string `json:"virtual_path"`
	Rule        string `json:"rule"`
	Event       string `json:"event"`
	Records     string `json:"records"`
	NewestFirst bool   `json:"newest_first,omitempty"`
}

// Frame is the type of an occurrence.
type Frame string

const (
	EventFrame     Frame = "event"
	RuleFrame      Frame = "rule"
	RuleVMFrame    Frame = "rule_vm"
	CommandFrame   Frame = "command"
	CommandVMFrame Frame = "command_vm"
)

// Occurrence is one run of an event, rule, VM or command. The raw times show
// the order of the records. They do not measure a duration.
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

// OpcodeOccurrence is one opcode in its parent frame.
type OpcodeOccurrence struct {
	Opcode string `json:"opcode"`
	Parent int    `json:"parent"`
	Line   int    `json:"line"`
}

// StackCount is the number of complete runs of one stack.
type StackCount struct {
	Stack []string `json:"stack"`
	Count uint64   `json:"count,string"`
}

// Replay is the result of a replay. It also reports the lines that it did not
// use.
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

// ReplayProfile finds the runs of one event in profiler records.
func (client Client) ReplayProfile(ctx context.Context, input ReplayInput) (Replay, error) {
	var result Replay
	err := client.Invoke(ctx, "profile_replay", input, &result)
	return result, err
}

// BytecodeRecord is captured bytecode with its Tcl source, as hexadecimal text.
type BytecodeRecord struct {
	CodeHex           string   `json:"code_hex"`
	SourceHex         string   `json:"source_hex"`
	CommandCount      int      `json:"command_count"`
	LiteralHex        []string `json:"literal_hex"`
	CommandMapHex     string   `json:"command_map_hex"`
	CommandMapOffsets [4]int   `json:"command_map_offsets"`
}

// Bytecode is captured bytecode with its Tcl source, as bytes.
type Bytecode struct {
	Code              []byte
	Source            []byte
	CommandCount      int
	Literals          [][]byte
	CommandMap        []byte
	CommandMapOffsets [4]int
}

// Disassemble decodes bytecode and finds the source range of each instruction.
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

// OperandKind is the size and sign of an operand.
type OperandKind string

const (
	Int1Operand  OperandKind = "int1"
	Int4Operand  OperandKind = "int4"
	Uint1Operand OperandKind = "uint1"
	Uint4Operand OperandKind = "uint4"
)

// Operand is a decoded operand. Kind keeps the size and sign of the original.
type Operand struct {
	Kind  OperandKind `json:"kind"`
	Value int64       `json:"value"`
}

// SourceRange is the part of the Tcl source that an instruction came from.
type SourceRange struct {
	StartByte int `json:"start_byte"`
	EndByte   int `json:"end_byte"`
	StartLine int `json:"start_line"`
	EndLine   int `json:"end_line"`
}

// Instruction is one decoded instruction. PC is its offset in the bytecode.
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

// BasicBlock is one block of the control flow graph.
type BasicBlock struct {
	StartPC int `json:"start_pc"`
	EndPC   int `json:"end_pc"`
}

// EdgeKind is the reason why control goes from one block to another.
type EdgeKind string

const (
	TakenEdge       EdgeKind = "taken"
	FallthroughEdge EdgeKind = "fallthrough"
	GotoEdge        EdgeKind = "goto"
)

// FlowEdge connects two bytecode addresses.
type FlowEdge struct {
	FromPC int      `json:"from_pc"`
	ToPC   int      `json:"to_pc"`
	Kind   EdgeKind `json:"kind"`
	Lane   int      `json:"lane"`
}

// ControlFlow is the graph of basic blocks.
type ControlFlow struct {
	Blocks []BasicBlock `json:"blocks"`
	Edges  []FlowEdge   `json:"edges"`
}

// Disassembly is decoded bytecode, its source and its control flow.
type Disassembly struct {
	Build               string        `json:"build"`
	HandlerSource       string        `json:"handler_source"`
	HandlerSourceSHA256 string        `json:"handler_source_sha256"`
	LiteralHex          []string      `json:"literal_hex"`
	Instructions        []Instruction `json:"instructions"`
	ControlFlow         ControlFlow   `json:"control_flow"`
}

// DisassembleProfile decodes a record in hexadecimal text. See Disassemble for
// bytes.
func (client Client) DisassembleProfile(ctx context.Context, bytecode BytecodeRecord) (Disassembly, error) {
	var result Disassembly
	record, err := json.Marshal(bytecode)
	if err != nil {
		return result, err
	}
	err = client.Invoke(ctx, "profile_disassemble", string(record), &result)
	return result, err
}

// InstructionAt finds an instruction by its bytecode address.
func (disassembly Disassembly) InstructionAt(pc int) (Instruction, bool) {
	i := sort.Search(len(disassembly.Instructions), func(i int) bool {
		return disassembly.Instructions[i].PC >= pc
	})
	if i >= len(disassembly.Instructions) || disassembly.Instructions[i].PC != pc {
		return Instruction{}, false
	}
	return disassembly.Instructions[i], true
}

// Target finds the instruction to which a branch goes. The second result is
// false if the instruction is not a branch.
func (disassembly Disassembly) Target(instruction Instruction) (Instruction, bool) {
	if instruction.TargetPC == nil {
		return Instruction{}, false
	}
	return disassembly.InstructionAt(*instruction.TargetPC)
}
