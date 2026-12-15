# Planning and profiling types

[TypeScript manual](../../typescript.md#api-reference) · [Declarations](../../index.d.mts)

## Planning

| Type | Contract |
| --- | --- |
| `ObjectKind` | Union of the supported managed object kind names. |
| `JsonValue` | JSON scalar, array or object. Use it for kind-specific properties. |
| `Authority` | Configuration kind, writer and member IDs. |
| `EstateObject` | Object ID, desired kind-specific properties, prerequisite IDs and optional borrowed flag. |
| `Site` | Site name, listener and DNS member. |
| `Manifest` | Application, revision, authorities, sites, publication object and desired objects. |
| `Observation` | Discriminated by `state`. Present values include the revision, value, restoration status and optional owner. Versioned absence includes a revision. |
| `EstateInput` | Manifest and optional observed object/observation pairs. |
| `Ingress` | Listener ID and blue and green target IDs. |
| `Rollout` | Blue/green or a canary sequence. Canary weights are green basis points per ingress. |
| `Release` | Topology, blue and green revisions, ingress map and rollout strategy. |

[Estate preview](../../../protocol/docs/estate-preview.md) · [Application plan](../../../protocol/docs/application-plan.md)

## Profiling

| Type | Contract |
| --- | --- |
| `Counter` | Exact decimal text for a 64-bit counter. |
| `Occurrence` | Frame kind, subject, parent, log line bounds, raw ordering times, flow ID and TMM. |
| `BytecodeRecord` | Captured code and source in hexadecimal, command-map offsets, command count and optional literal slots. Encode the record as a JSON string when invoking disassembly. |
| `SourceRange` | Start and end byte offsets and line bounds in the handler source. |
| `Instruction` | Opcode, mnemonic, typed operands, optional control-flow targets and optional source mapping. |
| `Disassembly` | BIG-IP build, handler source and digest, literal slots, instructions, and the control-flow graph. |

```typescript
import { readFileSync } from "node:fs";
import { invoke, type BytecodeRecord } from "@tcl-lsp/bigip";

function firstBranch(record: BytecodeRecord) {
  const decoded = invoke("profile_disassemble", JSON.stringify(record));
  return decoded.instructions.find(instruction => instruction.target_pc !== null);
}

const record: BytecodeRecord = JSON.parse(readFileSync(process.argv[2], "utf8"));
console.log(firstBranch(record));
```

[Profile replay](../../../protocol/docs/profile-replay.md) · [Disassembly](../../../protocol/docs/profile-disassemble.md)
