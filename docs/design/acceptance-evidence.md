# Acceptance evidence

This matrix supports the [release checklist](../plan.md#acceptance-and-release)
and the [design milestones](layers.md#milestones). The initial review covers
published control main at
`3b93a691c410aa94d00c368044201ea5069781ea5af4a3d774eacbb2ba7b6125`, with
the `bigip-shared-object-v1` and `bigip-connections-v1` sibling pins.
Historical results are attributed below. A source reference identifies a
repeatable check to run on the next pinned candidate.

## Milestones

| Milestone | Evidence available | Evidence required to close |
| --- | --- | --- |
| 1. Contracts | The [execution contract](execution-contracts.md) and [conformance cases](api/conformance.md) define effects, footprints, capabilities, providers and recovery. The [binding protocol](../../bindings/protocol/docs/README.md) documents versioned requests. The [C secret tests](../../bindings/c/tests/secret/secrets_test.c) cover protected resolution. | Review contract parity and provider registration and lifetime. Record connected negotiation, including refusal of an incompatible ABI, and protected resolution from installed packages. |
| 2. Vertical slice | [Execution fixtures](../../crates/execution/tests/slice.rs) cover lost commit acknowledgement, no repeat dispatch, drift, and fence readback after a service restart. [Python fixtures](../../bindings/python/tests/adaptor/test_slice.py) exercise the public adaptor. | Record the complete [vertical-slice contract](layers.md#first-one-vertical-slice), including partial reads and aliases, wider and overlapping footprints, lease reacquisition, late submission after cleanup, cancellation, and recovery in a new process. Repeat the required cases through installed bindings. |
| 3. Operation breadth | The [plan](../plan.md#drivers-and-checked-execution) records scoped manual ConfigSync and an ordered tmsh pool and REST monitor fixture with intermediate readback and a final digest. The [workload record](../plan.md#workload-management) includes Declarative API retirement with one-DELETE recovery through both hosts. | Fill the [breadth matrix](api/conformance.md#breadth-of-operations) across direct, virtual transaction and estate paths as applicable. Include shared tables, staged artefact switches, task attribution, scoped save or sync, rename and reverse dependencies, declaration overlap, and both qualified mixed-driver effects and refusal. |
| 4. Mixed-driver policy release | The [traffic transcript](#lab-evidence) records HTTP reaching a changed native workload after a journaled ConfigSync. The ordered fixture supplies driver readback evidence. | Exercise LTM and WAF or Access as one staged release and verify the serving population. Capture the qualified publish and switch, fault and revert cases, and parity of the firewall-rule source edit from Rust, an installed binding and an estate stage. Include automatic and on-demand mode, incomplete shared context, and route refusal. |
| 5. Customer estate extension | The [VipPool design](planning.md#prove-both-boundaries-with-one-service) specifies a kind, placement, allocator and brownfield naming policy. | Exercise the same extension in Rust and one binding. Record round trip, preview without effects, allocation race and lost reservation reply, adopted name and execution-time allocation, verified drain and release, and provider-version mismatch. |
| 6. Installed languages | The [plan](../plan.md#sdks-hosts-and-the-remaining-compatibility-paths) records an installed Node.js ARM64 consumer with package-name imports, exact integers, callback classification, protected input, cancellation before send and durable recovery. [Package automation](../../tools/package-bindings.py) supplies per-language consumer checks. | Record outcomes by package, platform and runtime. Exercise native source or transport, rule and deployer or secret provider, link refusal, no-I/O navigation, callback teardown and reentrancy, redaction, cancellation with recovery, unknown states, endpoint equality and hash, partial-batch retry and ABI mismatch. |
| 7. Estate boundaries | The [recovery matrix](estate-recovery-matrix.md) records fixture and exact-build live coverage. The isolated pair showed single-push recovery and observed serving readiness after failover, abort and reopening before the durable decision, and same-host journal exclusion across processes. | Run the [same-service scenario](planning.md#prove-both-boundaries-with-one-service) with replaceable release strategy and operation provider. Verify independent participants, delegated DNS or allocation, the actual serving cohorts, bounded dispatch and unresolved-dependency compensation. The recorded pair has no provisioned GTM writer. Native following-participant refusal requires an independent eligible guest. |

## Release candidate verification

| Gate | Current evidence and next action |
| --- | --- |
| Published revisions and workspace | The steward confirmed both dependency tags and a clean, locked all-feature and all-target workspace check on `5aab2345`. On the integrated control SHA, confirm both sibling commits and run the [Rust workflow](../../.github/workflows/ci.yml), including workspace lint and tests, documentation and WebAssembly target checks. Retain the failing command, first failing test or job, and rerun result for any recovery. |
| Management bindings, manuals and packages | The steward confirmed the earlier manuals-coverage and GCC failures passed on `5aab2345`. Manuals run `50802112246` exposed a separate JSDoc 4.0.4 imported `Drivers` type failure. The published correction rendered the reference and resolved the Drivers link locally with JSDoc 4.0.4. Hosted verification and the full workflow result are pending in [run 50804290802](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290802). The next hosted manuals run passed JavaScript rendering and exposed four missing WebAssembly reference links. TypeDoc rendered both references after mapping the four browser types to their generated TypeScript pages. Verify the [management workflow](../../.github/workflows/bindings.yml) and [package and manuals workflow](../../.github/workflows/packages.yml) on that same control SHA. Reproduce package checks in clean consumers with the built artifact and record package digest, public entry points, platform, runtime, commands and scope. Attach additional installed checks to milestone 6. |
| Terraform and Ansible | Current detached Terraform and Ansible verification is local-only until publishable host revisions exist. Pin each published host separately and confirm its generated catalogue digest against the selected SDK. Repeat host fixtures and installed-provider or collection checks for import, preview, apply and journal recovery before booking live parity. Keep replacement, nested entries, generated writes and outstanding onboarding and engine cases open until they have matching evidence. |
| Live | Use the [lab inventory and reservations](../../WHITEBOARD.md#reservations) to align each run with its approved guest, objects and starting state. Capture exact build, role, carrier, operations, receipt and observations, including native effects, refusal, recovery and verified cleanup. Link preserved evidence and report pending journals and other retained resources to the steward. |
| Publication | Record the resulting remote revision of every accepted repository and rerun affected gates on those published revisions. Release remains open while any milestone or required acceptance check lacks evidence. The separate f5q-rs migration and then TypeScript work follow the rearchitecture gates. |

## Lab evidence

The private evidence store is `~/src/bigip-extract/extract-21.1.0.4/device-branch/`.
Relevant records for BIG-IP 21.1.0.4 build 0.0.3 include:

| Record | Scope |
| --- | --- |
| `estate-traffic-live-2026-12-21.txt` | Native workload, failover, one ConfigSync push with a dropped reply, recovered receiving revision and HTTP to the expected backend. |
| `estate-restart-before-live-2026-12-21.txt` | Pre-decision abort after coordinator death, peer reservation release and zero pushes. |
| `estate-namespace-live-2026-12-21.txt` | Same-host journal exclusion with separately launched SDK processes, one-push recovery and restored admission on the two peers. |
| `estate-group-revert-live-2026-12-21.txt` | Real group switch and reverse push with a fixture following-participant refusal, reopened readback and isolated pair cleanup. |
| `workload-stage-config-sync-ansible-2026-12-21.txt` and `workload-stage-config-sync-terraform-2026-12-21.txt` | Scoped host-path evidence for native workload staging and manual ConfigSync. |
