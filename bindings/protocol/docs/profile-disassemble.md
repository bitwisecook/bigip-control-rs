# profile_disassemble

[Protocol reference](README.md)

## Input

A single bytecode record as a JSON **string**. The record contains
`code_hex`, `source_hex`, `command_count`, `command_map_hex`,
`command_map_offsets`, and optional `literal_hex`. The supported opcode
table is from BIG-IP 21.1.0.1. The hex fields encode the bytecode, original source bytes and command-map streams.

## Output

The build, `handler_source`, `handler_source_sha256`, optional literal
slots, `instructions`, and `control_flow`. Instruction rows expose the
program counter, opcode, mnemonic, raw and typed operands, literal slot,
jump and fallthrough targets, and mapped source when available.
Control flow contains basic blocks and directed edges. Disassembly alone
leaves execution counts null.

## Example

Given a bytecode export in JSON Lines format, pass its first record to the bridge.

```sh
head -n 1 bytecode.jsonl |
  jq -Rs '{version:1, operation:"profile_disassemble", input:.}' |
  bigip-control-bridge binding | jq '.result.instructions[:3]'
```
