# Planning and profiling types

[TypeScript manual](../../typescript.md#api-reference) · [Declarations](../../index.d.mts) · [Declarations of the protocol](../../protocol/index.d.mts)

## Planning

| Type | Contract |
| --- | --- |
| `JsonValue` | JSON scalar, array or object. Use it for properties that are different for each kind. |
| `Authority` | Authority kind, writer and member IDs. |
| `EstateObject` | Object ID, desired properties, IDs of the objects that it depends on, and optional borrowed flag. |
| `ServingPath` | Site name, listener and DNS member. |
| `Manifest` | Application, revision, authorities, sites, publication object and desired objects. |
| `Observation` | `state` selects the type. A present object has a revision, a value, a restorable flag and an optional owner. A versioned absence has a revision. |
| `EstateInput` | Manifest and optional pairs of object ID and observation. |
| `Ingress` | Listener ID and blue and green target IDs. |
| `Rollout` | Blue/green or canary stages. A canary weight is the green basis points for one ingress. |
| `Release` | Topology, blue and green revisions, ingress map and rollout strategy. |

[Estate preview](../../../protocol/docs/estate-preview.md) · [Application plan](../../../protocol/docs/application-plan.md)

## Profiling

These types are in `bigip-control/protocol`, as is `EstateInput`.

| Type | Contract |
| --- | --- |
| `Counter` | Exact decimal text for a 64-bit counter. |
| `Occurrence` | Frame kind, subject, parent, log line bounds, raw times that show the order, flow ID and TMM. |
| `BytecodeRecord` | Captured code and source in hexadecimal, command-map offsets, command count and optional literal slots. For disassembly, pass the record as JSON text. |
| `SourceRange` | Start and end byte offsets and line bounds in the handler source. |
| `Instruction` | Opcode, mnemonic, typed operands, optional branch targets and optional source range. |
| `Disassembly` | BIG-IP build, handler source and digest, literal slots, instructions, and the control-flow graph. |

```typescript
import { readFileSync } from "node:fs";
import { invoke, type BytecodeRecord } from "bigip-control/protocol";

function firstBranch(record: BytecodeRecord) {
  const decoded = invoke("profile_disassemble", JSON.stringify(record));
  return decoded.instructions.find(instruction => instruction.target_pc !== null);
}

const record: BytecodeRecord = JSON.parse(readFileSync(process.argv[2], "utf8"));
console.log(firstBranch(record));
```

[Profile replay](../../../protocol/docs/profile-replay.md) · [Disassembly](../../../protocol/docs/profile-disassemble.md)
