# SDK acceptance from the agent work

Use this checklist with the [binding parity plan](binding-parity.md), the
[existing acceptance evidence](acceptance-evidence.md) and the
[estate recovery matrix](estate-recovery-matrix.md). The reference baseline is
the Control Offsite engineering handoff at `c49d60048bf166f81513f70dc8ab78e2f41c9d8b`.
Agent and fixture results inform the contract. Closure requires the reference
consumer to use the published SDK entry point for the matching case.

## SDK work

| Area | Work to close | First consumer check |
| --- | --- | --- |
| Inventory and saved state | Add bounded typed collection reads with continuation, provenance, coverage and observation revision. Distinguish running and saved configuration, and expose exact scoped rereads. | Replace an agent inventory shim. Interrupt and resume a scan, then invalidate its continuation when the source revision changes. Keep unknown fields and scoped object identities. |
| Live traffic and health | Keep both sides of connection translation. Add scoped tuple and persistence queries with bounded collection and timestamps. Separate administrative state, monitor state, priority eligibility, traffic-group role and iQuery state. | Follow an actual connection through translation and preserve attribution when the same IP occurs in multiple scopes. Report timeout and truncation separately from an empty table. |
| Logs, statistics and files | Add bounded, cancellable streaming for logs and protected artefacts. Preserve rotation gaps, source identity, sample time, length and digest. Qualify RRD reads by device, build, metric and window. | Replace the agent's read and audit-refresh shims. Exercise log rotation, a narrow reread after save, and archive streaming into a caller-owned sink. |
| Estate observation and onboarding | Keep configured topology, modelled paths and observed data separate. Provide versioned graph fragments and scoped readiness evidence. Support brownfield reads without workload adoption or write permission. | Discover a hand-managed pair and a multi-site DNS estate. Keep role, placement and the unobserved segments visible. |
| Workload attribution and planning | Expose a replaceable, bidirectional binding provider that reports source revision, conflicts and shared dependencies. Make placement a pure operation over immutable evidence and host rules. | Swap a description-based binding resolver for a sidecar, then replay placement with the same ownership and refusal rules. |
| Native and declared effects | Use typed engine footprints, capability checks, protected inputs and independent readback. Distinguish the saved declaration from realised objects. Preserve uncertain delivery across restart. | Route one native and one AS3 change through the checked submission and inspection API and verify the same outcomes when a reply is lost. |
| Distributed execution | Define versioned plans, receipts, atomic admission, scoped reservations, assignment epochs and durable submit permits. Provide conformance tests for replaceable workers and stores. | Replace a worker and coordinator after a possible send. Refuse an expired or duplicate permit before dispatch and preserve inspection evidence. |
| HA, ConfigSync and maintenance | Establish current ownership and peer evidence per traffic group. Check replacement readiness, scoped sync, drain and entry separately. | Verify a replacement before draining, and verify all affected traffic groups independently for an active/active maintenance case. |
| TLS proof | Resolve inherited profiles and configured SNI or reviewed dynamic selection. Require fresh served proof for each applicable member and selection path. | Reconcile configured serial and fingerprint with fresh served evidence. Withhold completion for missing members or a changed selection rule. |
| Encrypted UCS | Pin the archive and restore operation to a physical member. Use a protected streaming sink and independent inspection after a lost reply. Qualify same-appliance and replacement restore separately. | Verify the archive digest and restore effect through a reference consumer using host-supplied storage and secret references. |
| Native bindings | Inventory every applicable Rust public contract. Expose native types, errors, lifecycle, cancellation and recovery in each binding. Native packages call the library in process. WebAssembly covers portable contracts and uses an explicit trusted host for privileged operations. | Run installed consumer tests with no SDK bridge executable available. Compare dispatch counts, exact integers, refusal types, receipt state and cancellation effects. |
| Structured logs and OpenTelemetry | Reuse the [telemetry provider contracts](api/operations.md#telemetry-without-coupling). Expose structured events and optional host-configured OpenTelemetry logs, traces and metrics. Keep stable run and attempt IDs independent of sampling. | Correlate an SDK call and its queued work across restart. Verify redaction, bounded metric labels and unchanged execution with export disabled or unavailable. |

## Encrypted UCS recovery across worker restarts

Start with a fresh private journal on durable storage. Publish one encrypted
archive, interrupt cleanup, and restart the worker with the same journal.
Require the same window and archive receipt after restart, successful retirement
of the owned device artefact, and zero newly admitted work on a third invocation
in the same window. Exercise reopening an existing journal at its original path
as a separate compatibility case.

The Control Offsite release workflow defines the three-invocation check using a
packaged CronJob, a fresh persistent volume, and an isolated fixture appliance.
The independent lab2 capture establishes appliance-side encrypted backup
evidence. SDK acceptance requires the reference consumer to repeat its checks
through the public SDK carrier, streaming sink and recovery API. [Packaged
recovery gate](https://github.com/bitwisecook/bigip-estate-reference/blob/13cb23d7d249cfb23bf7ffa0a943b2b7d7b6b3ce/docs/k3s-lab.md#backup-scheduling-on-k3s)
· [Lab2 and K3s evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/4b14f83848884ad6698f34af865a43ffffaaa09c/docs/lab-validation.md#lab2-encrypted-backup-and-k3s-journal-recovery)

## Ownership and evidence

Keep site policy, external endpoint provider clients, watches, scheduling,
queue names, cache retention, OpenTelemetry export, secret stores, S3 and UI
in the host or consumer. The SDK owns the types, scoped device operations and
evidence required to replace those components. Share configuration parsing
and archive fidelity through the existing sibling crates.

Record API presence, fixture conformance, installed consumer proof, live
qualification and scale evidence separately. Name the exact SDK and consumer
revisions, bindings and platforms. For live proof, include appliance build,
role, carrier and authority scope. Record unsupported cases explicitly.
Neither a green build nor a reference shim qualifies a public SDK path.

Start with bounded read-only inventory and live traffic, where the agent can
replace its current calls without changing device state. Work on native
binding parity in parallel when the underlying contract is stable. This
checklist does not release any lab, protected journal or final-audit gate.
