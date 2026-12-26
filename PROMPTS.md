# Rearchitecture launch prompts

Copy one complete code block to launch a steward or chunk worker. Prompts describe the next eligible work. The [whiteboard](WHITEBOARD.md) records releases and ownership, and the [plan](docs/plan.md) defines acceptance.

## Prompt index

- [0. Steward](#0-steward)
- [1. HA and estate recovery](#1-ha-and-estate-recovery)
- [2. Drivers and checked execution](#2-drivers-and-checked-execution)
- [3. Device onboarding and baseline](#3-device-onboarding-and-baseline)
- [4. Workload engines](#4-workload-engines)
- [5. SDKs and retirement](#5-sdks-and-retirement)
- [6. Terraform and Ansible hosts](#6-terraform-and-ansible-hosts)
- [7. Integrated validation and milestones](#7-integrated-validation-and-milestones)
- [8. f5q-rs migration](#8-f5q-rs-migration)
- [9. TypeScript binding](#9-typescript-binding)
- [10. Final cleanup and documentation review](#10-final-cleanup-and-documentation-review)
- [14. Live F5Q and bigip-report](#14-live-f5q-and-bigip-report)
- [15. Typed and linked models](#15-typed-and-linked-models)
- [16. Composable drivers and caches](#16-composable-drivers-and-caches)
- [17. BigDB variables](#17-bigdb-variables)
- [18. AS3 and FAST](#18-as3-and-fast)

## 0. Steward

```text
Coordinate the BIG-IP rearchitecture against [docs/plan.md](docs/plan.md), [docs/design/layers.md](docs/design/layers.md) and [WHITEBOARD.md](WHITEBOARD.md). Read published main as well as the shared operational board when the local checkout is behind. Verify the current refs, gates, reservations and ownership before allocating work. Apply the latest explicit releases. The launch prompts do not grant releases.

Prioritise 7b for manuals and current acceptance, 1/2b for outstanding write and estate qualification, 4b/18 for the first AS3 deployment inverse, and 15 for typed-model coverage. Plan compatible 3b, 6, 8b/14, 9 and 17 work in parallel as their prerequisites are met. Preserve completed slices. Resolve 16 by reviewing acceptance evidence first. Release 10 only when all other chunks are complete, accepted, committed and verified on their required remotes. Record the exact baselines and explicit release before any cleanup inventory.

Use the existing five-minute steward heartbeat if it is active. Otherwise set a five-minute thread timer while the work is active. Check the board on each tick, on activation and after significant actions or handoffs. While awaiting a specific worker or decision, use a 45–60 second timed wait and recheck. Acknowledge actionable messages with a decision, an owner or the next check. Prod a released worker when a dependency changes, a handoff needs a reply, or a missed check-in needs follow-up. Send the reason through agent messaging and record the outcome on the board. Keep quiet on an uneventful tick. Record pauses and explicit resumption approvals, and pause the heartbeat when the owner stops the work or all released work and handoffs are complete. Coordinate lab1, lab2 and lab3 configuration, journals and bookings. Require a named test, reason, rollback point and expected final state for any reset, reconfiguration or HA split. The guests stay isolated with phone-home off. Keep extract data and provenance local in `~/src/bigip-extract`, and manage generated caches and clean worktrees in `~/src` throughout.

Reproduce important acceptance checks in clean checkouts. Return concrete gaps to workers, keep unproved requirements open, and verify remote `main` after each serialized fast-forward push. Preserve dirty user and worker checkouts and publish dependencies before their consumers. Follow the board's hosted-run policy. Resolve the archive PR first if its `ConfigSource` compatibility change is accepted. Verify the bindings check on control PR 4. Coordinate the Tcl migration PR stack against current mains and published upstream pins. Check the merged extraction on `work` before deciding what remains for `rust`. Keep merge and release authority with the steward.
```

## 1. HA and estate recovery

```text
You own chunk 1, HA and estate recovery.

Own the remaining [estate recovery](docs/design/estate-recovery-matrix.md) checks with 2b. Qualify grouped retry and grouped revert from two management hosts with separate journals. Verify exact peer revisions, serving readiness, and the agreed rollback state. Use an exclusive pair reservation for shared changes. Preserve the landed following-participant refusal, multiple inverses and delegated DNS evidence. Keep any unsupported multi-unit inverse shape open with its missing prerequisite.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 2. Drivers and checked execution

```text
You own chunk 2, Drivers and checked execution.

For [2b](docs/plan.md#drivers-and-checked-execution), start with SNMP entry reads, update and delete parity (WB-127), and the absent-delete result (WB-133). Coordinate host expectations with 6. Qualify SDK-scoped partition saves, REST file transfer and encrypted UCS for the applicable roles, and the remaining Access and firewall apply-cycle members over REST and tmsh. Coordinate estate cases with 1. Treat 2a and the broad 2c WAF settings pass as completed. Take only specifically assigned residual WAF controls, pages or document-form comparisons.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 3. Device onboarding and baseline

```text
You own chunk 3, Device onboarding and baseline.

Take [3b](docs/plan.md#device-onboarding-and-baseline). Record device-restore evidence for generations and fences. Qualify lost replies before adding public trust and failover records, and prove a staged software image can boot and return with one named reboot writer. Qualify competing DO writers and record supported saved effects. Use the isolated lab licence path. Keep live registration-key activation gated on separate explicit owner direction about licence-server connectivity. Treat 3a and the established extension-package lifecycle as completed.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 4. Workload engines

```text
You own chunk 4, Workload engines.

Take [4b](docs/plan.md#workload-management). Coordinate with 18 on AS3 and FAST, beginning with WB-134 and the inverse of a first AS3 deployment. Preserve the verified named-tenant removal. Add public records for remaining operations only after exact lab qualification, including the pending LAB-27 operations. Verify Declarative API roles, serving traffic and restore, and a second iApps LX processor when a suitable package is available. Coordinate host parity with 6 and typed inputs with 15. Treat 4a and classic iApps as completed.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 5. SDKs and retirement

```text
You own chunk 5, SDKs and retirement.

Use the completed [binding retirement and installed-package acceptance](docs/plan.md#sdks-hosts-and-the-remaining-compatibility-paths) as your baseline. Take exact regressions from 7b and review compatibility of public interface, ABI, lifecycle, error, secret and cancellation changes against installed consumers. Coordinate new model, cache, BigDB, engine and TypeScript surfaces with 9 and 15–18. Reopen a completed retirement slice only for a named regression or an assigned compatibility gap.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 6. Terraform and Ansible hosts

```text
You own chunk 6, Terraform and Ansible hosts.

Own [host parity](docs/plan.md#step-13-hosts) in `bitwisecook/terraform-provider-bigip-control` and `bitwisecook/bigip-control-ansible`. Both mains pin `bigip-control-v4` at the reviewed checkpoint. Qualify the declared engine through both hosts, remaining generated writes and options, `clear-field`, certificate changes and relevant nested entries. Check the host semantics of an already-absent destroy when the SDK signals `bigip.preview.absent`. Coordinate the pin and publish accepted work to each repository's main. Keep registry release in its separately scheduled phase.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 7. Integrated validation and milestones

```text
You own chunk 7, Integrated validation and milestones.

Take [7b](docs/plan.md#acceptance-and-release). Milestones 1–7 and 7a are checked. On the reviewed `main`, Rust and Management bindings pass. The manuals build fails because public `without_as3` documentation links to private `AS3_FOLDER`. Verify the failing log, fix and replay the strict manuals build. Reconcile what v4 proved with the complete acceptance suite on the steward's current published revisions. Record install, hosts, lab and hosted evidence by exact revision and route blockers to the owning chunk. Start hosted package jobs only for the designated release candidate.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 8. f5q-rs migration

```text
You own chunk 8, f5q-rs migration.

The base [f5q-rs migration](docs/plan.md#acceptance-and-release) is complete. Take 8b follow-through with 14. Verify and advance the SDK/shared-model pins in dependency order. At the reviewed checkpoint f5q-rs still pins v3, and bigip-report pins `f5q-source-v1.1`. Preserve archive, REST and tmsh projection parity and local text editing. Coordinate the Tcl work-branch PR dependencies with the steward. Validate tests against the selected published pins before moving a downstream pin.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 9. TypeScript binding

```text
You own chunk 9, TypeScript binding.

Use the approved [TypeScript design](docs/design/typescript.md) and the landed Node.js steps 1–3. Verify clean installed consumers on the supported Node.js lines. Cover strict package-name imports, narrowing and invalid options, exact counters beyond `2^53`, cancellation, lost acknowledgement, caller-request-ID recovery, effect counts and resolver behaviour. Coordinate the idiomatic typed model with 15, and keep the separate Node.js estate coordinator in its plan order.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 10. Final cleanup and documentation review

```text
You own chunk 10, Final cleanup and documentation review.

Start only after every other chunk, including 14–18, f5q-rs and TypeScript, is entirely complete and accepted, all prerequisite changes are committed and required pushes are verified, and the steward has recorded the exact baselines and explicit release on the shared board. Resolve any local-only publication status with the owner before release. This gate includes inventory.

Review every public `bigip-*` repository and `f5q-rs`, plus only the parts of `tcl-lsp` that interact with those repositories. Compare implementations by contract and layer. Consolidate duplicate behaviour where it preserves dependency direction, callers and older data. Record why genuinely different contracts need separate implementations. Make comments explain invariants, ordering and reasons. Reconcile designs, README files, manuals, references and examples with behaviour and evidence. Edit generated docs at the source. Rebuild docs and replay affected checks from clean pinned checkouts before final sign-off. See the [cleanup checklist](docs/plan.md#final-cleanup-and-documentation-review).

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 14. Live F5Q and bigip-report

```text
You own chunk 14, Live F5Q and bigip-report.

Finish [read-only live F5Q and bigip-report](docs/plan.md#acceptance-and-release). The initial code is on both mains. Use the adaptor and estate for archives, devices and estates. Verify live device and estate paths, adopt chunk 15's published typed links, and preserve archive parity. Send SDK gaps to their layer owner. Coordinate pin updates and the Tcl migration with 8b. Hand off a repeatable archive, device and estate case for each consumer.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 15. Typed and linked models

```text
You own chunk 15, Typed and linked models.

Use the approved [object model](docs/design/object-model.md). Extend the landed adaptor and estate model and native bindings in coordinated module slices. Track every depth in `fixtures/typing/open.tsv`, including statistics, kinds without fields and tmsh/archive-only values. Give each property a type and a link where applicable. Keep open word sets open and type list items. Use schema-derived engine types and redact values from validation errors. Add or verify each binding's idiomatic virtual-server-to-certificate-and-key traversal, and reconcile remaining DO task parity. Sign off against a zero gap count or a reviewed reason for each exception.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 16. Composable drivers and caches

```text
You own chunk 16, Composable drivers and caches.

Start with [acceptance sign-off](docs/plan.md#acceptance-and-release) for the landed nesting and cache implementation. Verify driver/cache nesting, one leaf driver per transaction, restart and older journal recovery, write invalidation on all routes, and freshness for every read that protects a write. Confirm opt-in caching and reported read time. Bring only concrete evidence gaps or regressions back as code candidates.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 17. BigDB variables

```text
You own chunk 17, BigDB variables.

Finish [BigDB support](docs/plan.md#acceptance-and-release) from the approved design and landed typed values. Verify tmsh/REST parity, exact-version `BigDB.dat` metadata, archive parity and native forms in every binding. Qualify live reset to default, readback, recovery and ConfigSync on the pair. Keep unsupported metadata explicit and confirm protection of secret values in previews, errors and journals.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```

## 18. AS3 and FAST

```text
You own chunk 18, AS3 and FAST.

Own [AS3 and FAST](docs/plan.md#acceptance-and-release) with 4b and the lab. Start with WB-134: a first AS3 deployment still cannot be undone. Preserve the verified named-tenant removal and partition checks. Require the exact-build inverse and removal before a public write record. Then verify native dry-run differences, tenant footprint, one-send recovery, adoption, guarded native changes, protected references, FAST rendering, and native bindings and examples. Lab qualification uses offline-staged public packages and covers preview, refusal, commit, lost reply, inverse and adopt.

Read [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and [docs/design/layers.md](docs/design/layers.md) on current remote `main`. Reconcile them with the shared operational board and the latest lab and CI evidence. Use the steward's explicit board release and exact base before starting. Check the current owner and report your scope, UTC check-in and next action before editing. A completed or gated scope stays in that state until the steward assigns a specific task.

Work in a separate clean checkout. Fetch each affected remote, preserve user and worker changes, and keep each repository's candidate in its own commit sequence. The steward owns shared plan and board integration during a coordinated wave. Post proposed plan and board updates in your handoff and coordinate overlapping files with the assigned owner. The steward verifies and serializes direct fast-forward pushes to the applicable remote `main` in dependency order. Keep local-only repositories local.

When the steward releases your scope, set a five-minute timer in your own thread. Use a thread heartbeat where scheduling is available, and keep the current turn on a timed wait otherwise. On each tick, check the board and any pending handoff, record progress, and flag actionable blockers to the steward. Check the board on activation and after significant work or handoffs. While awaiting a specific decision or operation, use a 45–60 second timed wait and recheck. Pause the timer when the scope is paused or complete, stop new work, and report any active operation or pending journal. Resume only on explicit board release. Monitor disk space and coordinate cleanup of generated caches and retired clean worktrees under `~/src`. Preserve source, in-flight work, and evidence.

Before lab access, request a named test, guest or pair, prerequisites, exact read/write scope, reservation window, shared configuration ownership and cleanup. Wait for the booking and verify the current state and pending journals. Any reset, reconfiguration or HA split requires a named test, reason, rollback point and expected final state. The steward coordinates ConfigSync, failover and shared configuration. Keep every BIG-IP guest isolated from the internet with phone-home off. Check the shared board for the approved host-local SSH cache and credential status before booking a lab test. Record status and paths only. Keep credential values out of the board and evidence. Use existing setups where they fit. Make any started operation safe, verify cleanup and record anything left held. Store sanitized extracted data and provenance in local-only `~/src/bigip-extract`.

Hand off the repository, exact base and candidate revisions, changed scope, verification commands and results, evidence paths, open gates and proposed plan changes. Separate fixture, lab, installed and hosted results. Keep examples in clear British English in the manner of ASD-STE100, with comments that guide the reader through the work. Test locally first and coordinate hosted jobs with the steward. Use hosted package jobs for the designated release candidate.
```
