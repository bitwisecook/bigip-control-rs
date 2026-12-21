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
| 7. Estate boundaries | The [recovery matrix](estate-recovery-matrix.md) records fixture and exact-build live coverage. The isolated pair showed single-push recovery and observed serving readiness after failover, abort and reopening before the durable decision, and same-host journal exclusion across processes. A [published fixture](../plan.md#drivers-and-checked-execution) records reverse order and single dispatch for multiple independent inverses after restart. | Run the [same-service scenario](planning.md#prove-both-boundaries-with-one-service) with replaceable release strategy and operation provider. Verify independent participants, delegated DNS or allocation, the actual serving cohorts, bounded dispatch and unresolved-dependency compensation. The recorded pair has no provisioned GTM writer. Native following-participant refusal requires an independent eligible guest. |

## Release candidate verification

| Gate | Current evidence and next action |
| --- | --- |
| Published revisions and workspace | The steward confirmed both dependency tags and a clean, locked all-feature and all-target workspace check on `5aab2345`. On the integrated control SHA, confirm both sibling commits and run the [Rust workflow](../../.github/workflows/ci.yml), including workspace lint and tests, documentation and WebAssembly target checks. Retain the failing command, first failing test or job, and rerun result for any recovery. |
| Management bindings, manuals and packages | The steward confirmed the earlier manuals-coverage and GCC failures passed on `5aab2345`. Manuals run `50802112246` exposed a separate JSDoc 4.0.4 imported `Drivers` type failure. The published correction rendered the reference and resolved the Drivers link locally with JSDoc 4.0.4. The [hosted manuals job](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290802/job/156785986134) advanced to the Wasm reference and failed there. TypeDoc 0.28.15 with TypeScript 5.9.3 exited 4 for four public types referenced by `BrowserArchive`: `Device`, `RunStatus`, `Run` and `WaitOptions`. The published correction on `d7da7e86` maps all four browser types to their generated TypeScript pages. The steward rendered both TypeDoc references and checked all four links locally. See the hosted results below for each tested revision. Verify the [management workflow](../../.github/workflows/bindings.yml) and [package and manuals workflow](../../.github/workflows/packages.yml) on that same control SHA. Reproduce package checks in clean consumers with the built artifact and record package digest, public entry points, platform, runtime, commands and scope. Attach additional installed checks to milestone 6. |
| Terraform and Ansible | Current detached Terraform and Ansible verification is local-only until publishable host revisions exist. Pin each published host separately and confirm its generated catalogue digest against the selected SDK. Repeat host fixtures and installed-provider or collection checks for import, preview, apply and journal recovery before booking live parity. Keep replacement, nested entries, generated writes and outstanding onboarding and engine cases open until they have matching evidence. |
| Live | Use the [lab inventory and reservations](../../WHITEBOARD.md#reservations) to align each run with its approved guest, objects and starting state. Capture exact build, role, carrier, operations, receipt and observations, including native effects, refusal, recovery and verified cleanup. Link preserved evidence and report pending journals and other retained resources to the steward. |
| Publication | Record the resulting remote revision of every accepted repository and rerun affected gates on those published revisions. Release remains open while any milestone or required acceptance check lacks evidence. The separate f5q-rs migration and then TypeScript work follow the rearchitecture gates. |

## Hosted results

The table records the 2026-12-21 13:13 UTC check of each published revision.

| Control revision | Rust | Management bindings | Binding packages and manuals |
| --- | --- | --- | --- |
| `3b93a691` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290971) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290906) | [Failed in the Wasm TypeDoc step](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290802). The package jobs were skipped. |
| `deb05fc3` | [Failed in Clippy](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50805345315/job/156789552905) | [Failed in Check Rust builds](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50805345275/job/156789551794) | [Failed in Wasm TypeDoc](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50805345334/job/156789552472) |
| `d7da7e86` | [Failed on the HA fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806265882/job/156792703310) | [Failed on the Declarative workload fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806265823/job/156792703348) | [Failed in Tcl reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806265887/job/156792703637) |
| `dbbc6cf7` | [Failed on the HA fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806879800/job/156794803949) | [Failed on the HA fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806879825/job/156794804012) | [Failed in Tcl reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806880025/job/156794804691) |
| `f822b0ae` | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50807990472) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50807990369) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50807990408) |
| `a0fb7929` | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50808057053) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50808057040) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50808056990) |

Both `deb05fc3` failures report `clippy::too_many_lines` in
`grouped_revert_reopens_multiple_independent_inverses_in_reverse_order` in
`crates/control/tests/traffic.rs` (172 lines against a limit of 100). Preserve
the restart, reverse-order and dispatch assertions when shortening the
fixture. Rerun its exact-build case and locked all-target Clippy before
checking both hosted workflows on the correction SHA.

The `d7da7e86` Management bindings job reports
`clippy::struct_excessive_bools` on the test-only `Appliance` in
`crates/control/tests/declared_workload.rs`. The corrective fixture keeps the
lost-reply, property readback and member-attribution assertions. Rerun the
targeted suite and default-feature all-target Clippy. The steward replayed
both strict CI Clippy selections, five Declarative tests, the 25-case HA
overlay and the hold-only fixture before publishing both corrections at
`f822b0ae`.

The `d7da7e86` and `dbbc6cf7` manuals jobs rendered both TypeDoc references,
then `make docs-native` exited 2 with missing `Profile.html`. A focused
Tcl 8.6.19 replay confirmed that the object reference selects four missing
Tcl class pages: `Profile.html`, `DnsServerVirtual.html`, `FirewallPolicy.html`
and `WafPolicy.html`. The accessor descriptions exist in `Adaptor.html`.
The correction links those four Tcl entry points to the generated adaptor
methods, with all ten object destinations verified locally. The next hosted
manuals run reached a stale Python archive link to
`bigip_control.transport.SCF.html`. The archive format pages now point to the
`bigip_control.ArchiveDriver` class page generated by Sphinx. Full hosted
manual validation remains open.


The locked, offline all-feature workspace replay on published `a0fb7929` passed 833 cases in the sandbox. Four targets had 18 failures from denied localhost socket binds. Every affected case passed a loopback-enabled replay from the same compiled test targets.

## Targeted package and fixture checks

| Scope | Revision and result |
| --- | --- |
| C and C++ on macOS ARM64 | The release package helper passed on published control `3b93a691`, with Rust 1.100.1, Apple Clang 21, and sibling commits `0bb9549f` and `5559b052`. Three clean C consumers compiled against the extracted headers and linked the packaged static library for adaptor transactions, secret resolution and transport callbacks. Fixtures exercised lifetime, cancellation, recovery, redaction and structured refusal. A bridge request for protocol version 999 returned `bigip.protocol.version`. The C/C++ tarball SHA-256 was `634a2bacf894ec29d03e1156c52f31b596624f78537235ae0ef7d76d890408af`. Incompatible native ABI negotiation, other platforms and replay on the selected release revision remain open. |
| Go on macOS ARM64 | The installed native adaptor suite passed 29 top-level cases on candidate `98f83ffd` with Go 1.27.5. The installed bridge request and loopback HTTPS driver checks also passed. The steward independently replayed the installed checks and published the isolated header discovery and Go environment fixes at `dbbc6cf7`. Other package platforms are open. |
| Software install recovery | The steward independently replayed 18 software and onboarding tests and strict targeted all-feature Clippy for the receipt fix, published at `0d3afd45` and recorded in `e9bcbb99`. Live file custody, install effects, writer exclusion and reboot remain open. |

## Installed coverage for the later TypeScript design

The installed JavaScript smoke test reopens a committed run by its known run
ID. Separate checkout tests cover post-admission cancellation. The later
TypeScript installed tests still need request-ID recovery after cancellation
or a lost acknowledgement, with device-effect counts and no secret
re-resolution where applicable, through both onboarding and workload. They
also need narrowing of onboarding readiness, workload preview or outcome and
structured errors from unknown values, invalid option refusal, and exact
counters above 2⁵³.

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
