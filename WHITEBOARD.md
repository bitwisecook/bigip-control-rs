# BIG-IP rearchitecture whiteboard

The steward coordinates [the plan](docs/plan.md), integration, and lab access here. [PROMPTS.md](PROMPTS.md) has one copyable prompt for every numbered chunk. Workers use this board in the shared checkout even when developing in a separate checkout. The steward reviews handoffs, verifies their scope, and publishes accepted commits directly to remote `main`.

Last steward check-in: 2026-12-21 UTC, after the isolated HA drill and cleanup.

## Assignments

| Chunk | Owner | State | Next action |
| --- | --- | --- | --- |
| 0. Steward | Available for handoff | Ready | Reconcile claims, book lab slots, and check CI on the latest main. Keep the plan and lab inventory current. |
| 1. HA and estate recovery | Unassigned | Ready | Same-host scoped journal drill passed. Review multiple independent inverses and the remaining cross-host, unmanaged-writer, native refusal, and DNS requirements. |
| 2. Drivers and checked execution | Unassigned | Ready | Pinned SSH statistics and the label investigation are complete for their scope. Advance live mixed-driver readback and refusal, role coverage, and actual sample time and reset epoch. |
| 3. Device onboarding and baseline | Unassigned | Ready | Provisioning settlement passed 17 baseline fixtures. Continue independent baseline work. Positive DO still needs an eligible live setup and disposition of the old receipt before reusing its authority. |
| 4. Workload engines | Unassigned | Ready | Declarative API request binding passed the public SDK fixture. Claim an eligible native, iApps, iApps LX, or Declarative workload path. |
| 5. SDKs and retirement | Unassigned | Ready | Installed Node 26 ARM64 fixture passed. Extend platform and binding coverage or claim a remaining legacy API retirement. |
| 6. Terraform and Ansible hosts | Unassigned | Ready | Reconcile provider and collection candidates with current main. Advance replacement, nested entries, generated writes, and live parity by engine. |
| 7. Integrated validation and milestones | Unassigned | Ready | Rust CI and the linked-object regression passed on `9d27bee0`. The later manual coverage and GCC declaration failures reproduced locally and have targeted fixes. Recheck both workflows and validate the remaining installed, host, and live matrix. |
| 8. f5q-rs migration | Unassigned | Waiting | Begin the migration after the other rearchitecture gates. Inventory regressions earlier if the steward assigns it. |
| 9. TypeScript binding | Unassigned | Waiting | Start after the rearchitecture and f5q-rs. Submit the idiomatic TypeScript design for steward review before implementation. |

## Lab configuration

| Resource | Last verified state | Reuse and coordination |
| --- | --- | --- |
| lab1 on tank | BIG-IP 21.1.0.4 build 0.0.3. Standby. `control-ha` In Sync. | DO RPM absent. The old DO task and journal remain open. Check with the steward before any DO change. |
| lab2 on tank | BIG-IP 21.1.0.4 build 0.0.3. Active. `control-ha` In Sync. | Supports reuse of the current isolated serving and statistics configuration. The last trial removed its scratch resources. |
| Shared pair | Sync-failover. Auto-sync and full-load-on-sync disabled. Existing `client`, `ha`, and `server` VLANs. Both guests have no IPv4 or IPv6 default route. | Keep the current setup for tests it supports. Treat ConfigSync, failover, trust and shared objects as pair-wide. Both guests stay on the isolated tank VLANs with no internet. |

## Reservations

| Resource | Owner | Status | Scope |
| --- | --- | --- | --- |
| lab1 | Steward assigns | Available by reservation | Compatible requests may share the guest with explicit read and write boundaries. |
| lab2 | Steward assigns | Available by reservation | Compatible requests may share the guest with explicit read and write boundaries. |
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

## Handoffs

- Every review handoff includes the commit, checkout, changed scope, verification commands and results, evidence, and open items with owners. The steward checks the acceptance criteria and either integrates the work or returns concrete revisions to the worker.
- Previous workers completed their assignments for this handoff. Claim the numbered chunk here when launching its [prompt](PROMPTS.md). Record the baseline revision and scope so the steward can detect overlap.
- The scoped HA drill’s transcript is `estate-namespace-live-2026-12-21.txt` in the lab evidence repository. The final independent device check confirmed lab1 standby, lab2 active, both In Sync, and no default routes.
