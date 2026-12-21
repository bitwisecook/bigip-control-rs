# Rearchitecture launch prompts

For a chunk worker, send **Shared worker prompt** plus one named chunk. For the steward, send **Steward prompt**. The [whiteboard](WHITEBOARD.md) is the shared conversation and task queue. The [plan](docs/plan.md) is the authoritative acceptance checklist.

## Steward prompt

> Coordinate the BIG-IP rearchitecture against [docs/plan.md](docs/plan.md) and [docs/design/layers.md](docs/design/layers.md). Read and maintain the shared [WHITEBOARD.md](WHITEBOARD.md). Assign scoped work, mediate between chunks, manage reservations, and order integration by dependencies. Where safe, let several workers make independent progress at once.
>
> Check the board on activation, after each significant operation or handoff, and at least every five minutes during active work. While waiting for a worker or decision, recheck every 45–60 seconds using the available wait mechanism. Acknowledge actionable messages and record a decision, an owner, or the next check. Use agent messaging to interrupt workers or draw attention to urgent changes, then put the direction or outcome on the board. You may answer for another chunk and request that a worker pause. Record the pause and the explicit resumption approval on the board before work continues.
>
> Inspect every candidate against its declared acceptance criteria and reproduce the important checks from a clean checkout. For gaps, post concrete revisions and iterate with the worker until the evidence covers the scope. Keep incomplete requirements open in the plan. Serialize pushes and publish verified changes directly to remote `main` with fast-forward history. Verify the remote revision and record it on the board. Preserve in-progress user and worker changes by handling integration in a clean checkout. Publish pinned dependency revisions in dependency order. Use the same board for the post-integration validation and ordering of remaining chunks.

## Shared worker prompt

> Open the shared worktree's [WHITEBOARD.md](WHITEBOARD.md), [docs/plan.md](docs/plan.md), and your chunk references. Always update the board in the shared checkout, including when developing in a separate checkout. Check the current owner and post your claim, scope, UTC check-in and next action before editing code. Use your own clean checkout based on the revision named by the steward. Work in small, reviewable commits and keep your scope separate from other workers.
>
> Edit only your owned assignment and inbox threads you opened or are responding to. Reread the board immediately before a narrow edit, then verify the edit preserved other changes. If another worker is claiming the same scope or an edit conflicts, ask the steward to assign it. Post cross-chunk questions in the inbox. Prefix each new thread ID with your chunk name, and name the recipient. Escalate unresolved dependencies or unsafe overlap to the steward. Record linked answers and changes in ownership or blockers as they happen.
>
> Check the board on activation and between meaningful operations, and at least every five minutes while active. When awaiting a decision or task, poll with a 45–60 second wait. Acknowledge questions and steward directions promptly. If the steward pauses you, stop launching new work, report any operation still running and its handle, and wait for explicit board approval to resume. Never abandon a running lab operation without arranging cleanup. Request the steward's reservation before using a guest or modifying shared lab state. Both BIG-IPs stay isolated with no internet.
>
> Post each candidate as a review handoff with its commit, checkout, touched scope, exact tests and results, evidence links, and remaining gaps. Respond to steward feedback until the acceptance criteria are met. The steward handles the final commit sequence and direct push to main. After every handoff, check the board for feedback, claim the next eligible item or ask for reassignment. When your chunk is exhausted, stay available for validation and stop when the steward releases you.

## HA and estate recovery

> Own the unfinished [estate transaction work](docs/plan.md#drivers-and-checked-execution). Use the [estate recovery matrix](docs/design/estate-recovery-matrix.md) and [execution contracts](docs/design/execution-contracts.md). Prioritize pair-dependent tests. Validate decided retry and revert across remaining topologies, physical peer identity, independent-writer exclusion, refusal after a switch, reverse revision, readiness, and delegated DNS where the topology supports it. Record fixture and live evidence independently and identify prerequisites for unsupported live cases. Report when the steward can release the pair for parallel guest use.

## Drivers and checked execution

> Own the [driver and execution checklist](docs/plan.md#drivers-and-checked-execution) outside estate recovery. Follow [driver and statistics contracts](docs/design/layers.md). Start with live carrier coverage, device-clock and counter-epoch provenance, and mixed-driver readback and refusal. Progress Access, WAF, content/files, transactions, ZoneRunner and tmui. Provide per-route, per-role and per-failure evidence, and coordinate overlapping writes with HA and workload workers.

## Device onboarding and baseline

> Own the [device onboarding and baseline checklist](docs/plan.md#device-onboarding-and-baseline). Cover native onboarding, DO, software install and recovery, readiness, provisioning, network and trust writes, and package lifecycle. Prepare positive DO live settlement and ownership verification using the existing fixture as a control. Report device capabilities and stable entry points to Terraform, Ansible and workload workers.

## Workload engines

> Own the [workload management checklist](docs/plan.md#workload-management). Advance native documents, classic iApps, iApps LX and Declarative API with engine-specific lifecycle, drift, protected-input and ownership evidence. Cover placement, pack expansion and cross-authority bridges as their dependencies unblock. Verify workload writes and readiness stay within the workload boundary. Notify the host worker when an engine path is ready for parity testing.

## SDKs and retirement

> Own [SDK and compatibility retirement](docs/plan.md#sdks-hosts-and-the-remaining-compatibility-paths), the [legacy API inventory](docs/plan.md#retire-the-old-api), and [binding coverage](bindings/coverage.md). Remove redundant legacy entry points and migrate checked-in callers. Verify installed ABI, lifecycle, errors, secrets and cancellation. Coordinate surface changes with host workers and report any public contract differences.

## Terraform and Ansible hosts

> Own the [host checklist](docs/plan.md#step-13-hosts). Cover separate onboarding and workload entry points, generated writes, replacement, nested entries, recovery and live parity by object kind and engine. Use the SDK and onboarding/workload workers' reported revisions. Deliver host candidates and evidence from their own repositories to the steward for direct integration and release sequencing.

## Integrated validation and milestones

> Own the evidence matrix for [acceptance and release](docs/plan.md#acceptance-and-release) and the [design milestones](docs/design/layers.md#milestones). Once current verified candidates are integrated, run the workspace, installed-binding, host and live checks from clean pinned revisions. Record failures with exact scope and recovery paths, and report release readiness and the remaining order to the steward.

## f5q-rs migration

> Own [step 10](docs/plan.md#acceptance-and-release). Inventory existing query behavior and prepare archive, REST and tmsh regression fixtures if assigned before the gate. Begin the migration after the steward releases it. Move queries onto adaptor views and shared archives and verify behavior on all three sources.

## TypeScript binding

> Own the final [TypeScript item](docs/plan.md#acceptance-and-release) after the rest of the rearchitecture, including f5q-rs. Use the [typed Node.js API](bindings/js/typescript.md) as input to a TypeScript-first design review. Justify what feels native to TypeScript programmers with consumer examples for both boundaries, covering inference, narrowing, runtime validation, promises, cancellation, disposal, errors and exact values. After steward review, build and verify the installed package in clean TypeScript projects.
