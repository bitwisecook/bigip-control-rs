# Implementation plan for the estate SDK

[Design overview](README.md) · [Ordered tasks](implementation/tasks.md) · [Acceptance cases](implementation/conformance.md)

**[CARS](cars.md) is the governing contract for both systems.** Enforce Consistency first, then Accuracy, Resilience and Speed. Read the [success criteria](cars.md#what-success-certifies) before selecting any task.

**Specification for implementation. No task has been certified.** Build a single SDK that a small customer can use in one process. A customer with a controller can drive those same decisions individually. The first device pack is BIG-IP. The first useful write is [one website on a pair](implementation/driver.md#one-pair-from-an-empty-start).

## How to use this plan

1. Read [CARS](cars.md) and the invariants below. Find the first [task](implementation/tasks.md) whose predecessors have evidence. Work on one task, with one failing example first. A document, a generated signature and an ignored test are all insufficient evidence.
2. Open that task's source locations and its linked contract. Compare the actual target checkout with the [repository map](implementation/tasks.md#repository-map). Record a changed assumption before coding against it. The design branch contains the specification. Build against the agreed integration head with these documents present.
3. Translate each assigned case into assertions on **returned values, durable records and attempted side effects**. Use fakes for every external boundary in the first pass. Add a negative control that fails when the guard under test is removed. Never infer live support from a fixture.
4. Implement the smallest complete change. Keep existing safety checks when replacing APIs. Re-run each earlier applicable test. Deliver the [evidence record](implementation/tasks.md#completion-record) and remaining unsupported cases. On the next invocation use those records to choose the next task.

| If your task concerns | Read this next | Produce |
|---|---|---|
| A local application or an external controller | [Driver](implementation/driver.md) | One decision loop, two invocation styles and an exact stop reason |
| Input through per-device configuration | [Compiler](implementation/compiler.md) | A sealed graph, typed bindings, authority plans and physical views |
| Permissions, effects and restarts | [Execution](implementation/execution.md) | A conditional checkpoint, one permitted attempt and recovery evidence |
| Standard library and bindings | [Extension work](implementation/extensions.md) | A qualified operation or a working native substitution |
| Sequencing and scope | [Task list](implementation/tasks.md) | A narrow change with named dependencies, source locations and tests |
| Observable behaviour | [Conformance](implementation/conformance.md) and [fixture data](implementation/cases.json) | Reproducible traces and negative assertions |

These pages specify the new behaviour. The linked domain chapters give field definitions and detailed examples. The earlier critique records historical objections. Legacy APIs describe the starting code. If two normative statements still disagree, reproduce the conflicting input, protect existing state and resolve the discrepancy before enabling that effect. There is no requirement to preserve an obsolete API or import a superseded trial format. Never discard an unsettled real operation.

## Invariants for every change

| ID | Enforced by | Required behaviour |
|---|---|---|
| I00 | Job settlement | Apply CARS in order. Check the entire functionally equivalent configuration and the latest accepted head before reporting job success. Retain the report and its limitations. |
| I01 | Definition resolver | Resolve exact immutable pins through authenticated assignments. Preserve the same workload bytes across estates. Keep a portable onboarding root independent of its assigned devices. |
| I02 | Registry | A literal, supplied read and customer provider undergo the same type, scope, coverage, age and ownership checks. Unknown or partial evidence never proves absence. |
| I03 | Graph compiler | Derive dependencies and joins from declarations, selected roles, relationships and native effects. No numeric tier sort, implicit direct path or empty unresolved cohort. |
| I04 | Shared resolver | **All required shared installations of one workload must succeed or be exactly reusable before its first configuration write.** Owner grants stay separate. A failed owner operation cannot be bypassed by attaching a name. |
| I05 | Planner | Preview makes zero external mutations. Separate tentative capacity from reservation. Bind durable identities before deriving names. A material change requires a new exact candidate. |
| I06 | Reducer | Each required deployment must succeed. Bind each required value. Only then offer the consumer. Recheck authority before dispatch. Service checks belong to the caller. |
| I07 | Executor | Acknowledgement, submission, success and service health are distinct. Inspect uncertainty. Deduplicate identical events. Conflicting evidence protects the scope. |
| I08 | Store | One authoritative history per conflict domain. Persist the attempt before sending. Commit output and graph progress together. Recovery never invents success or releases a possibly consumed right. |
| I09 | Device pack | One common writer per sync group and separate member obligations. Include hidden writes, ownership boundaries, sync, save and activation. Reject unqualified effects. |
| I10 | API and bindings | Direct and controlled execution use one reducer and one journal. All bindings can implement all provider shapes locally. No daemon, periodic discovery, silent retry loop or controller dependency. |
| I11 | Recovery | Protect active, pending, uncertain and retained consumers. Reverse only authorised changes after inspecting the current state. Never compensate another owner's successful release as part of application rollback. |
| I12 | Evidence | Explanations identify paths, sources, reasons and next safe steps within the reader's rights. No secrets, hidden counts or protected content in public output or fixtures. |

### Decisions that remove implementation ambiguity

- **Scope of the shared prerequisite.** Use the full required closure of the admitted workload assignment, across its selected authorities. A global workload cannot start private or public configuration while one mandatory shared release is missing. Other workload assignments stay independent. A standalone shared or onboarding assignment uses its own closure. Only reachable imports participate. Resolve an optional branch before deciding it is inactive.
- **Scope of the later joins.** Once shared prerequisites are satisfied, apply the actual edges. A virtual server at East can have a different join from one at West. The controller may narrow when to proceed. It cannot change a dependency into a success. The SDK needs no external health provider to complete a deployment.
- **Failure boundary.** A refusal before Shop configuration means zero Shop device and service publication writes. Earlier authorised installation, reservation, identity, issuance and validation effects remain visible. Across owners and systems there is no assumption of atomic rollback. Failures after a prior successful version leave that version and its dependencies protected until an explicit transition proves otherwise.
- **Minimal installation.** A process can use files, a local durable authority, existing device and provider credentials, exact automated approval rules and the SDK. It needs no broker, networked planner, separate approval service or Control Offsite. A read-only session can omit even the writable store.
- **Scale.** A host may supply inventory, placement proposals, queue routing, live service policy, continuity accounting and resumption. It can replace storage through the same conditional protocol. A large host cannot bypass the SDK by supplying a prebuilt manifest.

## Delivery sequence

| Milestone | End-to-end demonstration | Release limit |
|---|---|---|
| Read-only pilot | Inspect the existing pair with partial visibility, identify owners, compile Shop and explain missing inputs | No write capability |
| Local deployment | Deploy or reuse the shared releases, deploy Shop and publish its A record from a single call. Restart at every side effect. Compare with individually driven steps | Qualified native path, scopes and providers only |
| Routed deployment | Unchanged workloads across the twelve selections. Include late values, private services, T3 and GTM. Demonstrate the host's optional holds separately | Each capability requires its own engine evidence |
| Concurrent operation | Competing demands, reservations, workers, maintenance and replacement providers with bounded reads | Distinguish SDK conflict protection from host service continuity |
| Mixed engines and distribution | Tenant and native overlap tests plus independently qualified providers and binding packages | Publish a capability matrix with gaps and tested versions |

The [qualification matrix](implementation/qualification.md) records tested versions, verified operations and remaining gates.

Apply the [five evidence gates](review.md#implementation-gates). In a local pilot, one person can own both sides of an integration test. Core tests require no private controller source. Test optional host behaviour using a public deterministic test driver. Keep host-specific findings in the private review.

## Handoff for a coding session

```text
Read docs/design/estate-stdlib/implementation.md and the assigned row in
implementation/tasks.md. Report the task ID, target revision, invariant IDs,
prior evidence, paths to touch and the first failing assertion.
Use the named fixtures and existing public boundaries. Do not fetch live
devices, vendor accounts or secrets for a fixture task.
Implement just this task. Retain the single planner and authority checks.
Report exact commands, failing then passing cases, attempted writes,
recovery evidence, untested paths and next eligible task.
If an effect lacks a supported implementation, return an explicit gap.
Never relax a predicate, edit expected results to match actual output,
mark an ignored test as a pass or report live support from a mock.
```
