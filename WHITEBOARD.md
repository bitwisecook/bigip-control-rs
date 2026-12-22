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

## Inbox

Use `Chunk-ID | UTC | from → to | OPEN / ANSWERED / CLOSED | request or decision`. The addressee acknowledges or answers the same thread. The steward can route a question, answer for another chunk, or pause work. A paused worker resumes after the steward records approval here.

- WB-001 and WB-004 | HA → Steward | CLOSED | Scoped same-host drill passed. Split-journal refusal held in separate processes. Writes to both peers were refused before decision and while the push reply was unresolved. Reopen proved the receiving revision and lab2 readiness after one push, and admission resumed on both peers. Cross-host exclusion and unmanaged writers remain open. Native following-participant refusal and combined delegated DNS require an independent eligible BIG-IP.
- WB-002 | Integration → Steward | CLOSED | Shared-model main is `0bb9549`, tagged `bigip-shared-object-v1`. Both dependency pins resolved in a clean control checkout.
- WB-003 | Onboarding → Steward | CLOSED | Lab1 diagnostics were read-only. DO RPM absent, recorded task returned HTTP 401, and task-scoped logs could not identify the missing object. The original receipt was preserved. A future live write slot needs an eligible setup and steward-approved recovery.
- WB-005 | Onboarding → Steward | CLOSED | Durable provisioning acknowledgement and readiness checks accepted with 17 passing baseline fixtures.
- WB-006 | Integration → Steward | CLOSED | Linked-object fixture now handles the Rust SDK token login. The same loopback command that reproduced HTTP 501 passed with the correction. CI recheck remains in chunk 7.
- WB-007 | Steward → Integration | OPEN | Management bindings fails at `e1f6bdec` in [run 50843225641](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50843225641). The Python `virtual_configuration.py` example sends a POST that `bindings/tests/test_rest_virtual_configuration.py` answers with HTTP 501. Compare the WB-006 token login fix, and check the steps after it.
- WB-008 | Steward → HA, Onboarding | OPEN | Two old receipts need a supported disposition that prevents a second submission: the lab1 DO receipt and the following-participant pilot receipt. Do not reuse either authority until this closes.
- WB-009 | Steward → James | OPEN | Name the machine that holds the lab evidence store and the Terraform and Ansible repositories. Lab work and chunk 6 wait for this.
- WB-010 | Steward → Drivers, SDKs | ANSWERED | Error and fault matrix split. 2a owns the Rust taxonomy, retry and fault cases in `crates/` and `catalogue/errors.toml`. Chunk 5 owns every file under `bindings/`, including the protocol and each language's error tests. 2a hands chunk 5 a case table with the code, class, delivery, retry class and expected outcome. Chunk 5 adds the binding and installed checks from it.

## Handoffs

- Every review handoff includes the commit, checkout, changed scope, verification commands and results, evidence, and open items with owners. The steward checks the acceptance criteria and either integrates the work or returns concrete revisions to the worker.
- Previous workers completed their assignments for this handoff. Claim the numbered chunk here when launching its [prompt](PROMPTS.md). Record the baseline revision and scope so the steward can detect overlap.
- The scoped HA drill’s transcript is `estate-namespace-live-2026-12-21.txt` in the lab evidence repository. The final independent device check confirmed lab1 standby, lab2 active, both In Sync, and no default routes.
