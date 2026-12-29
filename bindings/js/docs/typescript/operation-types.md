# Planning and profiling types

[TypeScript manual](../../typescript.md#api-reference) · [Source](../../index.mts) · [Source of the protocol](../../protocol/index.mts)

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

[Read a checked preview](estate/preview-step.md) · [Read a staged plan](application/application-plan.md)

## Profiling

These wire types are in `bigip-control/protocol`, as is `EstateInput`.
Use [ReplayInput](profile/replay-input.md) and [Replay](profile/replay.md)
for saved trace records. Use bytecode disassembly to inspect instructions
and control-flow edges from a bytecode export.

<a id="profile-input-and-output-diagram"></a>

<!-- diagram: linked dynamic-typescript-profiling-flow -->

![A saved file supplies the profiling operation. The result describes that input.](../../../../docs/guides/profiling-flow.svg)

| Type | Contract |
| --- | --- |
| `Counter` | Exact decimal text for a 64-bit counter. |
| `Occurrence` | Frame kind, subject, parent, log line bounds, raw times that show the order, flow ID and TMM. |
| `BytecodeRecord` | Captured code and source in hexadecimal, command-map offsets, command count and optional literal slots. For disassembly, pass the record as JSON text. |
| `SourceRange` | Start and end byte offsets and line bounds in the handler source. |
| `Instruction` | Opcode, mnemonic, typed operands, optional branch targets and optional source range. |
| `Disassembly` | BIG-IP build, handler source and digest, literal slots, instructions, and the control-flow graph. |

### Decode one branch

Save this example as `first-branch.mts`. Run it with the Node.js binding
installed, from the source tree or unpacked TypeScript manual.

<a id="read-the-first-branch-target"></a>

<!-- example-links: dynamic-wire-disassembly -->

```typescript
import { readFileSync } from "node:fs";
import { invoke } from "bigip-control/protocol";

const record = readFileSync("fixtures/profiler/branch-rule.jsonl", "utf8").split("\n")[0];
if (!record) throw new Error("expected one bytecode record");
const decoded = invoke("profile_disassemble", record);
const branch = decoded.instructions.find(instruction => instruction.target_pc !== null);
console.log(decoded.build, branch?.mnemonic);
```

```sh
node first-branch.mts
```

The [saved bytecode export](../../../../fixtures/profiler/branch-rule.jsonl)
prints `21.1.0.1-0.0.26 jumpFalse1`. The wire call expects one record
as JSON text. A control-flow edge describes a possible branch in that
bytecode. It does not prove that the branch ran.

[Profile replay](../../../protocol/docs/profile-replay.md) · [Disassembly](../../../protocol/docs/profile-disassemble.md)
