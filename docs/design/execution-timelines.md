# Checked execution boundaries

Use the sequence to locate a failure. Use the state diagram to choose the next
action. The device and estate flows share checked execution. An estate also
records its decision before switching its participants.

[Preview and qualification](#preview-and-qualification) · [Admit and commit](#admit-and-commit) ·
[Recover an uncertain result](#recover-an-uncertain-result) · [State and evidence](#state-and-evidence) ·
[Handle Python errors](../../bindings/python/docs/errors.md)

<a id="checked-execution-sequence"></a>

<!-- diagram: linked error-execution-sequence -->

![Three sequences show preview and qualification, journalled commit, and resolution of an uncertain result. Each sequence identifies the owner and evidence returned.](diagrams/error-execution-sequence.svg)

[Play or step through checked execution](diagrams/execution-timeline.html) · [Sequence source](diagrams/error-execution-sequence.dot)

## Preview and qualification

Application configuration supplies the desired values. The planner calculates
proposed changes from that configuration and the starting observations. The
orchestrator and estate add the participant order and dependencies. For a
single authority, the caller can start with the adaptor instead.

The adaptor asks the driver for the native reads needed to establish or refresh
the [baseline](../glossary.rst#term-Baseline). The driver encodes the request.
The transport carries it. The device replies through the same path. A loaded
view is a snapshot of those observations. A preview compares that evidence with
the draft. Qualification can read again and refuse a stale proposal. These steps
can return observations, a proposal or blockers before any configuration write.

## Admit and commit

The executor records a run and request ID on [admission](../glossary.rst#term-Admission).
The caller can retain that run ID without waiting for a terminal outcome. The
executor records the [attempt](../glossary.rst#term-Attempt) before the scoped
operation. The adaptor codec selects the native operation. The driver prepares
it and the transport sends it. The device reply and any qualified readback form
the evidence for the result.

At an estate preparation boundary, admitted participant runs can perform
prerequisite work and hold their reservations. Preparation is distinct from the
estate decision. The estate records that decision before it switches the
participants. It reports per-participant outcomes if the stage only partially
applies.

[Execution contract](execution-contracts.md) · [Estate decision and switch](layers.md#two-phases-with-a-durable-decision)

## Recover an uncertain result

An interrupted wait can leave an admitted run in progress. A possible delivery
without verified outcome can leave it [in doubt](../glossary.rst#term-In-doubt).
Reopen the same run with the same authority configuration. Read its retained
[receipt](../glossary.rst#term-Receipt). The adaptor can use the driver to inspect
the bound native task, fence or target. Keep the attempt held when these reads
cannot determine its effect. Use the resolved outcome before planning new work.

[Async wait and recovery](async-calls.md#recovering-an-admitted-run) ·
[What starts a second attempt](errors.md#what-starts-a-second-try)

## State and evidence

<a id="checked-execution-state"></a>

<!-- diagram: linked error-execution-state -->

![A draft and observations produce a qualified proposal or blocker. Admission starts the journalled run. Evidence governs preparation, application, uncertainty, resolution and checked restoration.](diagrams/error-execution-state.svg)

[State source](diagrams/error-execution-state.dot)

Admission and subsequent run transitions use the journal. **Recovered** describes
how the caller obtained evidence about the same run. The result is a run state
such as committed or not committed. **Reverted** describes the verified effect of
a separate checked inverse. The original run retains its own outcome. A stop
request cannot replace that inverse.

Read the state from `run.status()`. The journal has one of these words:

| State | Meaning | Next action |
| --- | --- | --- |
| `admitted` | The journal has the run. No attempt has a final result. | Wait for the outcome of the same run. |
| `prepared` | The steps before the switch are complete, and the run holds its locks. | Commit or stop the same run. |
| `in-doubt` | A change was possibly applied. | Reopen the same run and read its outcome. |
| `committed` | An attempt of this run made the change. | Use a checked inverse to restore the earlier values. |
| `satisfied` | The device has the desired values. This run does not prove that it made them. | Continue. Do not expect an inverse. |
| `not-committed` | Nothing took effect. | Load again, then review a new proposal. |
| `refused` | The device refused the change. | Read the cause before you change the request. |
| `lost-race` | An attempt of a different run won. | Load again, then review a new proposal. |
| `stopped` | The program stopped the run before an effect. | Submit a new request if you still want the change. |

The last six states are final.

The diagram shows the main transitions for an individual run. Inspect estate
status for the durable decision and the progress of each participant. A stage
can be partial while individual runs have different outcomes. See the
[estate recovery matrix](estate-recovery-matrix.md) for refusal and recovery
cases.
