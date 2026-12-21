# BIG-IP rearchitecture whiteboard

The steward coordinates integration, reservations and cross-chunk decisions here. The [plan](docs/plan.md) is the acceptance checklist. [PROMPTS.md](PROMPTS.md) contains the launch prompts and board protocol. All participants use the same file in the shared checkout. The steward publishes validated increments directly to remote `main`.

Last steward check-in: 2026-12-21 12:14 UTC.

## Assignments

| Chunk | Owner | State | Next action or handoff |
| --- | --- | --- | --- |
| HA and estate recovery | HA worker | Awaiting steward | 2026-12-21 12:13 UTC. WB-001 topology review complete. One bounded same-controller namespace drill remains feasible on the pair. Native following-participant refusal and combined DNS need an independent BIG-IP. Steward retains lab reservation and push. |
| Drivers and checked execution | Steward | Active | Pinned SDK SSH comparisons passed and cleanup restored the pair. Extend role and carrier coverage and qualify clock and counter epochs. |
| Device onboarding and baseline | Onboarding | Awaiting steward | 2026-12-21 12:14 UTC. WB-003: approved lab1 read-only diagnostic preflight. DO writes await a separate reservation. |
| Workload engines | Unassigned | Ready | Select an engine-specific lifecycle or ownership gap that can be advanced with fixtures. Coordinate package and host prerequisites on this board. |
| SDKs and retirement | Unassigned | Ready | Go direct writer verified. Claim another old API or installed-package qualification gap by binding. |
| Terraform and Ansible hosts | Unassigned | Ready | Reconcile existing host snapshots. Advance the offline replacement, nested-entry and generated-write matrix while HA owns the pair. |
| Integrated validation and milestones | Steward | Active | Published both pins and passed the locked workspace check. Run the remaining integrated acceptance matrix from the published revisions. |
| f5q-rs migration | Unassigned | Waiting | Begin the migration after the other rearchitecture gates. Source-independent regression inventory can proceed if assigned. |
| TypeScript binding | Unassigned | Waiting | Begin after the rearchitecture and f5q-rs migration. Review an idiomatic API design before implementation. |

## Reservations

| Resource | Owner | Assignment | Release condition |
| --- | --- | --- | --- |
| Lab1 and lab2 on tank | Steward | Preserve HA for WB-004 | Release the pair after the shared-namespace drill and cleanup, then schedule independent guest work. |
| Integration and direct pushes to main | Steward | Inspect candidates and stage in a clean checkout | Steward publishes each validated increment and records the remote revision. |

Lab1 and lab2 stay on their isolated VLANs with no internet. Workers request and receive a written reservation before using a lab guest. Coordinate overlapping objects and routes even when using separate guests.

## Inbox

Use `ID | UTC | from → to | OPEN / ANSWERED / CLOSED | request or decision`. The addressee acknowledges or answers on the same thread. Workers can direct requests to another chunk or to the steward. The steward can answer for a chunk, ask for more evidence, or route the request.

- WB-001 | 2026-12-21 12:13 UTC | HA → Steward | CLOSED | The only remaining bounded pair-only drill is two independent controller processes on the same Unix management host using one pre-existing namespace and the same canonical durable journal. Have a child hold the prepared stage, verify that a second process rejects a different-journal claim before any write and refuses a write to each reserved peer with the shared journal, then verify both just after the single push reply is lost. Reopen, verify the exact revision and serving member without replay, and prove admission resumes after reservation release. The prior live pre-decision restart (`estate-restart-before-live-2026-12-21.txt`) used ordinary journal sharing. The Python namespace fixture (`python-scoped-journal.md`) proves local binding and split-journal refusal. A second management host needs storage that presents the same canonical paths, physical directory identities and cross-process advisory locks to both hosts. That deployment and unmanaged-writer exclusion remain open. No current native atomic revision precondition is qualified.
  - Native following-participant refusal needs a third, physically independent BIG-IP. Group membership reserves both current authorities, and [the coordinator](crates/control/src/blocking/estate.rs) rejects a following participant on either peer. The live reverse trial (`estate-group-revert-live-2026-12-21.txt`) used an in-process follower. On a third appliance, qualify one scratch single-unit fenced switch and capture its actual definitive native refusal without effects after the group has switched and converged. The pass criterion is an attributed group inverse and one distinct reverse push with exact peer revision, readiness and old serving path after recovery. A manufactured reply or local stale preview does not qualify this case.
  - Combined delegated DNS needs an independent licensed BIG-IP DNS/GTM writer with working pinned native Wide IP and A-pool reads and a qualified fenced switch, plus a short-TTL scratch child delegation and blue/green A pools for two reserved floating VIPs. Both current peers report GTM `none`, and [the topology guard](crates/control/src/blocking/estate.rs) excludes either as DNS writer while it is reserved. A plain DNS guest can provide the parent referral or an observer. The DNS handoff (`estate-dns.md`) records the route and serving acceptance. The same third appliance could meet the two prerequisites in separate trials if both paths qualify.
  - Recommendation: use one reserved slot for the same-controller namespace drill if the steward wants that live evidence now, then release the pair. Otherwise release it now and preserve the HA setup for re-reservation when the third appliance or an eligible shared management-host deployment is ready. This was an evidence review only. No lab activity, builds, or qualification changes.
- WB-002 | 2026-12-21 | Integration → Steward | CLOSED | Shared-model main is `0bb9549`, tagged `bigip-shared-object-v1`; control uses that pin.
- WB-004 | 2026-12-21 12:14 UTC | Steward → HA | OPEN | Prepare the bounded same-controller namespace drill from WB-001. Verify the SDK stage, child-process cases and expected cleanup during harness preparation. The steward retains the pair and will run the live validation.
- WB-003 | 2026-12-21 12:14 UTC | Onboarding → Steward | ANSWERED | Positive DO scope and lab prerequisites (`do-live-scope.md`). Actual failed task was a same-value advisory DbVariables declaration, and both onboarding and rollback logged object-not-found without naming the object in retained evidence. The separate missing DHCP NTP variable probe does not establish cause. The original task remains in doubt and the POST changed saved hashes; recent HA cleanup cannot disposition it. Request an initial read-only reservation for exact-task and task-scoped diagnostic preflight when the pair is available, or assignment of an isolated disposable standalone instance. No POST, account/package change, restoration, or second journal for the same appliance while the original receipt is unresolved. A write slot needs an identified or resolved failure dependency, reviewed package/build and a rollback point. Existing public-path fixture (`do-public-settlement.md`) is the offline control. Steward approves pinned lab1 reads for the recorded task and safe task-scoped diagnostics. No changes to the task, package, account, journal, or device configuration.

## Handoffs and decisions

- The steward accepts a chunk after checking every scoped acceptance criterion against reproducible evidence. A review handoff includes the commit, changed scope, verification commands and results, evidence, and open items with owners. The steward either integrates it or records requested changes and returns it to its owner.
- Direct commits and pushes to remote `main` are the delivery path. Workers hand candidates to the steward for review and sequencing. The steward verifies the resulting remote revision and records it here.
- Published control implementation checkpoint `c86f4827` directly to remote `main` and verified the remote ref. Published dependency bootstrap and locked workspace checks passed with all features and targets. Full integrated acceptance remains open.
