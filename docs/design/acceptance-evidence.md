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
| Terraform and Ansible | The steward independently verified local Terraform `3e431b22` and Ansible `fd4bf42c` against SDK candidate `98f83ffd`. Both repositories still need canonical remotes and current-SDK replay before these results can count toward published acceptance. Pin each published host separately and confirm its generated catalogue digest against the selected SDK. Repeat host fixtures and installed-provider or collection checks for import, preview, apply and journal recovery before booking live parity. Keep replacement, nested entries, generated writes and outstanding onboarding and engine cases open until they have matching evidence. |
| Live | Use the [lab inventory and reservations](../../WHITEBOARD.md#reservations) to align each run with its approved guest, objects and starting state. Capture exact build, role, carrier, operations, receipt and observations, including native effects, refusal, recovery and verified cleanup. Link preserved evidence and report pending journals and other retained resources to the steward. |
| Publication | Record the resulting remote revision of every accepted repository and rerun affected gates on those published revisions. Release remains open while any milestone or required acceptance check lacks evidence. The separate f5q-rs migration and then TypeScript work follow the rearchitecture gates. |

## Hosted results

The table records the 2026-12-21 13:36 UTC check of each published revision.

| Control revision | Rust | Management bindings | Binding packages and manuals |
| --- | --- | --- | --- |
| `3b93a691` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290971) | [Node catalogue timeout](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290906/job/156785986229) | [Failed in the Wasm TypeDoc step](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290802). The package jobs were skipped. |
| `deb05fc3` | [Failed in Clippy](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50805345315/job/156789552905) | [Failed in Check Rust builds](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50805345275/job/156789551794) | [Failed in Wasm TypeDoc](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50805345334/job/156789552472) |
| `d7da7e86` | [Failed on the HA fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806265882/job/156792703310) | [Failed on the Declarative workload fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806265823/job/156792703348) | [Failed in Tcl reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806265887/job/156792703637) |
| `dbbc6cf7` | [Failed on the HA fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806879800/job/156794803949) | [Failed on the HA fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806879825/job/156794804012) | [Failed in Tcl reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806880025/job/156794804691) |
| `f822b0ae` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50807990472) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50807990369) | [Failed in Tcl reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50807990408/job/156798538642) |
| `a0fb7929` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50808057053) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50808057040) | [Failed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50808056990) |
| `09f04b32` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809170569) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809170542) | [Failed in Tcl reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809170464/job/156802544207) |
| `e2615274` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809670169) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809670255) | [Failed in Python archive reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809670280/job/156804272755) |
| `c7645990` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50810160699) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50810160746) | [Failed in Python archive reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50810160755/job/156805933132) |
| `a89185ab` | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50812150331) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50812150367) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50812150264) |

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
The correction published at `e2615274` links the four Tcl entry points to
the generated adaptor methods, with all ten object destinations verified
locally. Hosted runs on `e2615274` and `c7645990` advanced to a missing
`bigip_control.transport.SCF.html` reference. The steward published
`a89185ab` after verifying that all three Python archive pages link to the
`bigip_control.ArchiveDriver` class generated by Sphinx 8.2.3. The next hosted
manual failed on three stale Rust targets. Revision `1fac6122` corrected the
REST, tmsh and archive destinations after checking all links across 25,577
Rust reference pages. The [hosted job on that revision](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50814863521/job/156822105331)
rendered 137 manual pages and 255,849 reference pages, then failed in the
coverage inventory on a public Rustdoc glob. Revision `dd9c3647` corrected
re-export resolution and stale proof selectors. The locked local replay
verified 76,017 inventory entries, 8,241 scripted REST requests and 44 Rustdoc
proof targets. The first strict hosted replay then stopped on three pre-existing
archive Rustdoc warnings. Archive `e91d7b5` fixes those documentation links and
is published under `bigip-connections-v1.1`. The strict locked local archive
HTML and full 25-package inventory builds passed on the updated pin.
The [hosted manuals build](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50828078252/job/156867870032)
and [Pages deployment](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50828078252/job/156882382019)
passed on `d9b73c40` after correcting nine generated proof destinations and
five corresponding labels. HTTPS runtime reports and full package/platform
qualification remain open.

The [Management bindings job on `3b93a691`](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290906/job/156785986229)
hit the 180-second deadline in the first Node route-target fixture on Ubuntu
with Node 26.15.0 and the debug bridge. The same checker passed all 5157
templates in 127.46 seconds on macOS ARM64 at `3b93a691` with Node 26.15.1
and the release bridge. The steward reproduced the serial timeout on
`c7645990` with its locked debug bridge. Preserve the full catalogue and
both JavaScript and TypeScript paths on Node 18 and 26 in the CI replay.
The four-client replay verified all 5157 exact targets for each runtime and
source-form combination in 121.75 to 138.12 seconds on macOS ARM64 with the
locked debug bridge. A deliberate mismatch still failed. The hosted batches on
[`57899698`](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50813842526/job/156818589939)
and [`1fac6122`](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50814863079/job/156822102715)
reached 918 and 919 of 1,290 requests when the 180-second deadline expired.
The four Node-only cases now allow at most 360 seconds per client. Other clients
keep the 180-second default. All four Node 18/26 JavaScript and TypeScript
variants matched all 5,157 targets locally in 121.18 to 122.31 seconds with the
locked debug bridge. An explicit short deadline and a deliberate mismatch still
failed. Hosted `3be7238c` passed the offline catalogue stage and advanced to a
later Node step that invoked retired test files. Revision `088563fd` uses the
current eight layered native test files. Both Node runtimes passed 36 cases
locally without skips, and the TypeScript entry ran successfully. Full hosted
Management binding acceptance remains open.

## Workspace replay

The strict locked all-feature workspace replay on `3be7238c` with both
verified sibling pins passed all 855 tests. All-target all-feature Clippy and
Rustfmt also passed.

On published `a0fb7929`, the locked all-feature workspace run passed 833
cases directly. The four targets initially blocked by the local socket
sandbox passed another 18 cases on the same binaries with localhost
permission. On published `09f04b32`, a single locked offline all-feature
workspace run with socket permission passed all 854 tests. Full all-feature
all-target strict Clippy and all 854 workspace tests passed on `c7645990`.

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
| `lab3-offline-activation-2026-12-21.txt` | Licensed a separate standalone BIG-IP using offline activation. Verified isolated management, disabled phone-home, no default routes and a clean rollback snapshot. |
| `do-positive-settlement-live-2026-12-21.txt` | One acknowledged DO NTP POST on standalone lab3, named-task read loss, reopened journal, same-task settlement, native timezone effect and stored declaration ownership. Verified package cleanup and exact restored saved hashes. Saved effects beyond NTP and independent-writer exclusion remain open. |
