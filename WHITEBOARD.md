# BIG-IP rearchitecture whiteboard

The steward coordinates [the plan](docs/plan.md), integration, and lab access here. [PROMPTS.md](PROMPTS.md) has one copyable prompt for every numbered chunk. Workers use this board in the shared checkout even when developing in a separate checkout. The steward reviews handoffs, verifies their scope, and publishes accepted commits directly to remote `main`.

Last steward check-in: 2026-12-22 16:30 UTC.

**Release, 2026-12-22 16:28 UTC.** All chunks were paused at the 2026-12-21 checkpoint. James approved resuming wave 1 with no lab work: 7a, 5, 4a, 2a, 3a and 8a. The base revision is control `e1f6bdec`. Work from clean GitHub clones. All other scopes stay paused, and no lab access is released. Candidate 7a lands first. The steward lands the others one at a time and is the only editor of the plan and this board during the wave. Workers send board and plan updates in their handoffs.

## Assignments

| Chunk | Owner | State | Next action |
| --- | --- | --- | --- |
| 0. Steward | Available for handoff | Ready | Reconcile claims, book lab slots, and check CI on the latest main. Keep the plan and lab inventory current. |
| 1. HA and estate recovery | Unassigned | Paused | Needs exclusive use of the pair. Multiple independent inverses pass in fixtures and need live qualification. Cross-host exclusion, unmanaged writers, native following-participant refusal and delegated DNS remain open. |
| 2. Drivers and checked execution | 2a thread | 2a in progress, 2b paused | 2a: WAF codec and GUI coverage, checked named-field secret writes over SSH, and the error and fault matrix, in fixtures. Agree binding files with chunk 5. 2b: live role, carrier, sample time, counter epoch and mixed-driver qualification. |
| 3. Device onboarding and baseline | 3a thread | 3a in progress, 3b paused | 3a: typed licence activation and offline reload, network and trust writes, and service-specific readiness, in fixtures and Rust core only. 3b: DO saved effects and writer exclusion, package lifecycle, software install and reboot, live. One positive DO change has settled on lab3. |
| 4. Workload engines | 4a thread | 4a in progress, 4b paused | 4a: inventory-derived dimensions, cross-authority bridges, pack expansion, content artefacts, and deferred and protected inputs, in fixtures. 4b: live lifecycle, drift and ownership evidence by engine. |
| 5. SDKs and retirement | Chunk 5 thread | In progress | Retire the remaining legacy names and archive settings, migrate callers, and extend installed checks. Sole owner of `bindings/` during the wave, after 7a lands. |
| 6. Terraform and Ansible hosts | Unassigned | Paused | Both host repositories are local-only. Needs their location and remotes, the SDK surface from chunk 5, and engine evidence from chunks 3 and 4. |
| 7. Integrated validation and milestones | 7a thread | 7a in progress, 7b paused | 7a: fix the Management bindings workflow (WB-007). At `e1f6bdec` the Rust and manuals workflows passed. 7b: the full installed, host and live matrix and milestones 1 to 7. |
| 8. f5q-rs migration | 8a thread | 8a in progress, 8b waiting | 8a: archive, REST and tmsh regression fixtures and a pin upgrade plan, with no migration. 8b: migrate after the other rearchitecture gates. |
| 9. TypeScript binding | Unassigned | Waiting | Start after the rearchitecture and f5q-rs. Submit the idiomatic TypeScript design for steward review before implementation. |
| 10. Final cleanup and documentation review | Unassigned | Waiting | Starts only after every other chunk is complete and pushed, and the steward records an explicit release here. |

## Lab configuration

| Resource | Last verified state | Reuse and coordination |
| --- | --- | --- |
| lab1 on tank | BIG-IP 21.1.0.4 build 0.0.3. Standby. `control-ha` In Sync. | DO RPM absent. The old DO task and journal remain open. Check with the steward before any DO change. |
| lab2 on tank | BIG-IP 21.1.0.4 build 0.0.3. Active. `control-ha` In Sync. | Supports reuse of the current isolated serving and statistics configuration. The last trial removed its scratch resources. |
| lab3 | Standalone. Licensed by offline activation, with isolated management, no default routes and a clean rollback snapshot, per the 2026-12-21 records in the [evidence matrix](docs/design/acceptance-evidence.md#lab-evidence). | Not rechecked on 2026-12-22. Confirm its build and state before booking. The DO trial removed its package and restored the saved hashes. |
| Shared pair | Sync-failover. Auto-sync and full-load-on-sync disabled. Existing `client`, `ha`, and `server` VLANs. Both guests have no IPv4 or IPv6 default route. | Keep the current setup for tests it supports. Treat ConfigSync, failover, trust and shared objects as pair-wide. Both guests stay on the isolated tank VLANs with no internet. |

## Reservations

| Resource | Owner | Status | Scope |
| --- | --- | --- | --- |
| lab1 | Steward assigns | Not released | Compatible requests may share the guest with explicit read and write boundaries. |
| lab2 | Steward assigns | Not released | Compatible requests may share the guest with explicit read and write boundaries. |
| lab3 | Steward assigns | Not released | Standalone onboarding tests. |
| Pair-wide configuration | Steward assigns | Current HA configuration retained | Book both guests for ConfigSync, failover, trust, and overlapping writes. Plan any split or reset with the steward against a named test and recovery point. |

Post a request with the target guest or pair, test and time slot, read or write scope, exact partitions, objects or prefixes, setup prerequisites, shared operations, and cleanup. The steward records the approved scope and owner before access, using the existing setup whenever it fits. Check the current inventory and other reservations before touching the lab. If setup or observed state changes, post the discrepancy and ask for an updated booking before writing.

Workers track the scratch accounts, objects, files, tasks and journals they create. Remove or restore your own changes, verify the agreed post-test state, and post what changed before releasing the slot. Report anything that remains, including unsettled journals. The steward records the new baseline and preserves configurations that other chunks can reuse.

## Lab verification queue

Everything here must run on a real BIG-IP from a device with lab access. Cloud workers cannot reach the lab, so they add items through their handoffs and leave the matching plan item open. James or a lab worker runs them after the steward releases the lab and books the slot. Fixture evidence does not close an item.

Before the first run, confirm each guest's build, HA state, routes, free scratch space and open journals against [Lab configuration](#lab-configuration). For each item, record the control revision, guest, build, role, carrier, commands, receipt, readback and cleanup in the evidence store. Then set the state to `PASS` or `FAIL` with the evidence file name.

The setup column is the steward's reading of the plan unless the plan names the guest. Confirm it when booking.

| ID | Chunk | Setup | Verify on the device | State |
| --- | --- | --- | --- | --- |
| LAB-01 | 3b | lab1 | Find a supported disposition for the original DO receipt that prevents a second submission. Do this before any other DO write on lab1. | OPEN |
| LAB-02 | 1 | Pair | Find a supported disposition for the following-participant pilot receipt before repeating that pilot. | OPEN |
| LAB-03 | 1 | Pair, exclusive, two management hosts | Grouped retry and revert across independently configured hosts, and against a writer outside the shared journal. | OPEN |
| LAB-04 | 1 | Pair plus an independent eligible guest | Native refusal by the following participant after an earlier switch. | OPEN, needs equipment |
| LAB-05 | 1 | Two independent writable authorities plus a participant that can refuse | Multiple independent inverses in reverse switch order. | OPEN, needs equipment |
| LAB-06 | 1 | Provisioned GTM writer and scratch delegation | Delegated DNS cutover against the actual serving cohort. | OPEN, needs equipment |
| LAB-07 | 3b | lab3 | Complete saved-configuration effects of DO, and exclusion across independent DO writers. | OPEN |
| LAB-08 | 3b | Standalone guest | Licence activation, offline reload, service-specific readiness, and additional roles. | OPEN |
| LAB-09 | 3b | Standalone guest | Provisioning and management DNS/NTP effects, and exclusion across independent writers. | OPEN |
| LAB-10 | 3b | Standalone guest, then pair for trust | Typed network writes, then trust, device-group and failover lifecycle writes. | OPEN, needs 3a |
| LAB-11 | 3b | Standalone guest with a second boot volume and a snapshot | Software install and file custody, checked reboot with an exclusive writer, rollback, and recovery from an installed alternate slot. | OPEN |
| LAB-12 | 3b | Standalone guest | Extension package install, upgrade and removal, protection of staged bytes until the manager opens them, and package ownership of processors and templates. | OPEN |
| LAB-13 | 4b | One guest, scratch partition | Native workload readiness coverage. | OPEN |
| LAB-14 | 4b | One guest, reviewed template | Classic iApp creation, reconfiguration, retirement and template-input readback, with drift attribution and exclusion across writers. | OPEN |
| LAB-15 | 4b | One guest, iApps LX package | iApps LX lifecycle for each processor and installed package, with protected-input and block-ownership evidence. | OPEN |
| LAB-16 | 4b | One guest, further builds where available | Declarative API roles, workload effects, restore coverage and attributable proof of the applied version. | OPEN |
| LAB-17 | 2b | Pair, read-only where possible | Statistics by carrier and role beyond the serving-listener check. Device sample time, and counter epoch across a TMM restart and an explicit statistics reset. | OPEN |
| LAB-18 | 2b | One guest, disposable accounts | Access role by role, scoped partition saves, and checked named-field secret writes over SSH. | OPEN |
| LAB-19 | 2b | One guest, administrator and partition roles | Content and file evidence field by field, including encrypted UCS creation. | OPEN |
| LAB-20 | 2b | One guest | Transaction drop, REST restart and concurrency matrix, including the WAF bulk task and access apply. | OPEN |
| LAB-21 | 2b | One guest with Access and LTM policies | Apply-cycle activation and recovery for the remaining routes and field effects. | OPEN |
| LAB-22 | 2b | One guest with Advanced WAF provisioned | WAF apply, inverse, and policy comparison across carriers and documents. | OPEN |
| LAB-23 | 2b | One guest with Access and Advanced WAF provisioned | One mixed-policy prepare, switch and finish, with a failure in each phase and a fence refusal. | OPEN |
| LAB-24 | 2b | One guest | Ordered tmsh and REST changes with readback after each, and a refusal that keeps the earlier change without resending. | OPEN |
| LAB-25 | 2b | One guest with DNS provisioned | ZoneRunner record, zone, view and option changes, each with a dropped reply. | OPEN |
| LAB-26 | 2b | One guest | tmui save of each covered item, and recovery after a dropped reply without another save. | OPEN |
| LAB-27 | 6 | Set by each engine | Terraform and Ansible parity for the original object kinds, replacement, nested entries, generated writes and each onboarding and workload engine. | OPEN, needs host repositories |
| LAB-28 | 7b | Set by the acceptance matrix | Live parts of milestones 3, 4 and 7 on the published release revisions. | OPEN, runs last |

## Inbox

Use `Chunk-ID | UTC | from → to | OPEN / ANSWERED / CLOSED | request or decision`. The addressee acknowledges or answers the same thread. The steward can route a question, answer for another chunk, or pause work. A paused worker resumes after the steward records approval here.

- WB-001 and WB-004 | HA → Steward | CLOSED | Scoped same-host drill passed. Split-journal refusal held in separate processes. Writes to both peers were refused before decision and while the push reply was unresolved. Reopen proved the receiving revision and lab2 readiness after one push, and admission resumed on both peers. Cross-host exclusion and unmanaged writers remain open. Native following-participant refusal and combined delegated DNS require an independent eligible BIG-IP.
- WB-002 | Integration → Steward | CLOSED | Shared-model main is `0bb9549`, tagged `bigip-shared-object-v1`. Both dependency pins resolved in a clean control checkout.
- WB-003 | Onboarding → Steward | CLOSED | Lab1 diagnostics were read-only. DO RPM absent, recorded task returned HTTP 401, and task-scoped logs could not identify the missing object. The original receipt was preserved. A future live write slot needs an eligible setup and steward-approved recovery.
- WB-005 | Onboarding → Steward | CLOSED | Durable provisioning acknowledgement and readiness checks accepted with 17 passing baseline fixtures.
- WB-006 | Integration → Steward | CLOSED | Linked-object fixture now handles the Rust SDK token login. The same loopback command that reproduced HTTP 501 passed with the correction. CI recheck remains in chunk 7.
- WB-007 | Steward → Integration | OPEN | Management bindings fails at `e1f6bdec` in [run 50843225641](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50843225641). The Python `virtual_configuration.py` example sends a POST that `bindings/tests/test_rest_virtual_configuration.py` answers with HTTP 501. Compare the WB-006 token login fix, and check the steps after it.
- WB-008 | Steward → HA, Onboarding | OPEN | Two old receipts need a supported disposition that prevents a second submission: the lab1 DO receipt and the following-participant pilot receipt. Do not reuse either authority until this closes.
- WB-009 | Steward → James | OPEN | Name the machine that holds the lab evidence store and the Terraform and Ansible repositories. James will start lab work later from a device with lab access, using the [queue](#lab-verification-queue). The location is still needed for that and for chunk 6.
- WB-010 | Steward → Drivers, SDKs | ANSWERED | Error and fault matrix split. 2a owns the Rust taxonomy, retry and fault cases in `crates/` and `catalogue/errors.toml`. Chunk 5 owns every file under `bindings/`, including the protocol and each language's error tests and the shared table `bindings/tests/errors.json`. 2a hands chunk 5 a case table with the code, class, delivery, retry class and expected outcome. Chunk 5 adds the binding and installed checks from it.

## Handoffs

- Every review handoff includes the commit, checkout, changed scope, verification commands and results, evidence, and open items with owners. The steward checks the acceptance criteria and either integrates the work or returns concrete revisions to the worker.
- Previous workers completed their assignments for this handoff. Claim the numbered chunk here when launching its [prompt](PROMPTS.md). Record the baseline revision and scope so the steward can detect overlap.
- The scoped HA drill’s transcript is `estate-namespace-live-2026-12-21.txt` in the lab evidence repository. The final independent device check confirmed lab1 standby, lab2 active, both In Sync, and no default routes.
