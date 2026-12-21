# BIG-IP rearchitecture whiteboard

The steward coordinates integration, reservations and cross-chunk decisions here. The [plan](docs/plan.md) is the acceptance checklist. [PROMPTS.md](PROMPTS.md) contains the launch prompts and board protocol. All participants use the same file in the shared checkout. The steward publishes validated increments directly to remote `main`.

Last steward check-in: 2026-12-21 UTC.

## Assignments

| Chunk | Owner | State | Next action or handoff |
| --- | --- | --- | --- |
| HA and estate recovery | Steward | Review | Empty-plan compensation verified in 24 traffic fixtures. Scope the remaining live native refusal, independent-writer and DNS gates before releasing the pair. |
| Drivers and checked execution | Steward | Active | Pinned SDK SSH comparisons passed and cleanup restored the pair. Extend role and carrier coverage and qualify clock and counter epochs. |
| Device onboarding and baseline | Unassigned | Ready | Positive public DO settlement fixture verified. Prepare positive live DO deployment, package and baseline qualification; request a lab slot before writes. |
| Workload engines | Unassigned | Ready | Select an engine-specific lifecycle or ownership gap that can be advanced with fixtures. Coordinate package and host prerequisites on this board. |
| SDKs and retirement | Unassigned | Ready | Go direct writer verified. Claim another old API or installed-package qualification gap by binding. |
| Terraform and Ansible hosts | Unassigned | Ready | Reconcile existing host snapshots. Advance the offline replacement, nested-entry and generated-write matrix while HA owns the pair. |
| Integrated validation and milestones | Steward | Active | Validate approved candidates in a clean checkout. Publish shared dependencies before the main checkout depends on their unavailable revisions. |
| f5q-rs migration | Unassigned | Waiting | Begin the migration after the other rearchitecture gates. Source-independent regression inventory can proceed if assigned. |
| TypeScript binding | Unassigned | Waiting | Begin after the rearchitecture and f5q-rs migration. Review an idiomatic API design before implementation. |

## Reservations

| Resource | Owner | Assignment | Release condition |
| --- | --- | --- | --- |
| Lab1 and lab2 on tank | Steward | Preserve HA for estate qualification | Scratch validation cleanup confirmed. Release guests only after deciding whether the remaining viable tests need the pair. |
| Integration and direct pushes to main | Steward | Inspect candidates and stage in a clean checkout | Steward publishes each validated increment and records the remote revision. |

Lab1 and lab2 stay on their isolated VLANs with no internet. Workers request and receive a written reservation before using a lab guest. Coordinate overlapping objects and routes even when using separate guests.

## Inbox

Use `ID | UTC | from → to | OPEN / ANSWERED / CLOSED | request or decision`. The addressee acknowledges or answers on the same thread. Workers can direct requests to another chunk or to the steward. The steward can answer for a chunk, ask for more evidence, or route the request.

- WB-001 | 2026-12-21 | HA → Steward | OPEN | Determine the feasible live topology for native following-participant refusal and external-writer exclusion, then decide when to release the pair.
- WB-002 | 2026-12-21 | Integration → Steward | CLOSED | Shared-model main is `0bb9549`, tagged `bigip-shared-object-v1`; control uses that pin.

## Handoffs and decisions

- The steward accepts a chunk after checking every scoped acceptance criterion against reproducible evidence. A review handoff includes the commit, changed scope, verification commands and results, evidence, and open items with owners. The steward either integrates it or records requested changes and returns it to its owner.
- Direct commits and pushes to remote `main` are the delivery path. Workers hand candidates to the steward for review and sequencing. The steward verifies the resulting remote revision and records it here.
- The latest known control remote revision before this board was `6c41469f`. The validated control candidates include Go writer retirement, public DO settlement, the estate recovery matrix and the empty-plan compensation fix. The steward owns the clean acceptance run and direct push.
