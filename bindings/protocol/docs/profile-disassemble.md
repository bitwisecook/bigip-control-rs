# profile_disassemble

[Protocol reference](README.md)

## Input

One bytecode record as a JSON **string**. The record contains `code_hex`,
`source_hex`, `command_count`, `command_map_hex` and `command_map_offsets`. It can
also contain `literal_hex`.

The fields with names that end in `_hex` hold bytes as hexadecimal text: the
bytecode, the original source, the command map and the literals. The operation
decodes the opcodes of BIG-IP 21.1.0.1.

## Output

The build, `handler_source`, `handler_source_sha256`, the literal slots if the
record has them, `instructions` and `control_flow`.

Each instruction has:

- its program counter, opcode and mnemonic
- its raw and typed operands, and its literal slot
- its jump target and its fallthrough target, if it has them
- its source text, if the command map gives one.

The control flow contains basic blocks and directed edges. The execution counts
are null, because this operation does not read a trace.

## Example

This command sends the first record of a bytecode export in JSON Lines format.

```sh
head -n 1 bytecode.jsonl |
  jq -Rs '{version:1, operation:"profile_disassemble", input:.}' |
  cargo run --quiet --locked -p bigip-control-protocol --example requests -- /dev/stdin | jq '.result.instructions[:3]'
```
