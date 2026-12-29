# Estate recovery topology coverage

This matrix started with the Rust coordinator and checked execution paths at `9f638469`. Fixture entries use simulated native replies. Live qualification requires evidence from the intended carrier, build, role, and physical peers.

| Topology at coordinator restart | Required behaviour | Coverage at the audit |
| --- | --- | --- |
| Undecided group prepare with a durable reservation | Abort the preparation, release reservations, leave the original peer revision and serving path intact, and send no push | `recovery_before_the_decision_releases_the_group_reservation` in [traffic.rs](../../crates/control/tests/traffic.rs) |
| Decided group writer with a lost forward push reply | Reopen at the captured writer revision, send no duplicate push, and hold DNS until convergence and serving readiness agree | `lost_group_push_and_disagreeing_failover_views_keep_dns_on_the_old_cohort` and `deferred_group_retry_never_writes_prepare_markers_and_recovers_the_push` in [traffic.rs](../../crates/control/tests/traffic.rs) |
| Later refusal with an unstarted independent tail | Stop each outstanding preparation without driving it toward a switch. Persist each stop before starting group compensation | `grouped_revert_reopens_after_stopping_one_later_participant` in [traffic.rs](../../crates/control/tests/traffic.rs) |
| Later refusal after one independent participant has switched and its inverse route is unavailable | Preserve the compensation decision, hold the group inverse, and keep the old DNS path | `group_inverse_waits_if_an_independent_participant_already_switched` in [traffic.rs](../../crates/control/tests/traffic.rs) |
| One committed independent switch with an admitted atomic fenced inverse and a lost inverse reply | Resolve the bound inverse from durable evidence without replay. Recheck fresh inverse readback before restoring the group, then verify the exact reverse revision on both peers | `grouped_revert_proves_a_lost_independent_inverse_before_restoring_the_group` in [traffic.rs](../../crates/control/tests/traffic.rs) |
| Group inverse committed and reverse push accepted without reply | Reopen the exact reverse revision, retain the original serving path until readiness and convergence are verified, and send no duplicate reverse push | `recovers_one_reverse_config_sync_push_after_the_owned_inverse_commits` in [traffic.rs](../../crates/control/tests/traffic.rs) |
| Deferred writer and competing managed clients | Refuse overlapping writers through the same durable journal while the reservation is active, including an alternate logical label with ambiguous matching native group evidence | `independent_adaptors_cannot_write_either_peer_of_a_deferred_group` in [traffic.rs](../../crates/control/tests/traffic.rs). Scope excludes unmanaged writers and separate journals. |
| Independent participant satisfied an empty admitted plan before a later refusal | Verify that it owned no effects, record the completed compensation check without creating an inverse, and freshly recheck it before any earlier inverse | `grouped_revert_rechecks_a_satisfied_independent_participant_before_restoring_the_group` exercises the fixture acceptance below. |
| Multiple independent switches before a later refusal | Recover their inverses in reverse switch order. Recheck each restored successor before an earlier inverse, hold if it drifts, and leave group and DNS unchanged until the prerequisites are verified | `grouped_revert_reopens_multiple_independent_inverses_in_reverse_order` in [traffic.rs](../../crates/control/tests/traffic.rs). Covers two independent switches and one later refusal. Reopen after a lost inverse reply and verify one dispatch per inverse. Compare the reverse revision on both peers, wait for the serving peer's configuration readiness, and keep DNS on the original cohort. |
| Separate participants without a group, and a later refusal | Stop the unstarted tail, then switch back in reverse switch order. Recheck each restored participant before an earlier inverse. Stop at the first one that does not go back or that another writer changed: the ones before it keep their new state, the stage ends as `partial`, and the outcome of each says why. The message of the error names each device that keeps its new state. After an inverse in doubt, the stage stays `decided`, and recovery goes on from that inverse without a second send | [estate_revert.rs](../../crates/control/tests/estate_revert.rs). LAB-05 showed the old order, first to last, on three devices |
| Separate participants with a change in place before the switch, and a later refusal | Undo the change of each participant that did not switch, the one that refused too, before the first switch back. The order is the last participant first. The rules for another writer, for a failure and for an inverse in doubt are those of the row above. The message names each device that keeps a change from before its switch, with the objects | [estate_in_place.rs](../../crates/control/tests/estate_in_place.rs), and two tests of a stage in [cycle_revert.rs](../../crates/control/tests/cycle_revert.rs) |
| Separate participants with a change in place, and an abort before the decision: a prepare that fails, or a `stop` | Stop every participant first. With the policy `revert`, undo each change, the last participant first, with the rules of the row above. With `hold` or `retry`, send no undo. The stage ends as `aborted`, and the error and `first_failure` of the status name each device that keeps a change, with the objects. A step without a way back stays, and the other devices still undo theirs. After an undo in doubt, the stage is not final, and recovery goes on from that undo without a second send | [estate_in_place.rs](../../crates/control/tests/estate_in_place.rs) |
| One independent inverse with multiple native units, joined units, or a staged apply cycle | Require reviewed intermediate effects, restart boundaries and exact readback for the whole inverse before releasing group compensation | **Outside the qualified shape.** The independent direct admission and readback checks require the single-unit fenced form. |

## Locate the branch that owns recovery

Read the [journal](../glossary.rst#term-Journal) before acting on a partially applied estate. The durable decision and each participant's verified outcome determine the allowed recovery steps. The rows below identify which cases have fixture evidence. Match live claims to the published carrier, build, role and peers.

<a id="estate-recovery-matrix-flow-diagram"></a>

<!-- diagram: linked execution-flow -->

![The host submits a request ID. The journal stores the admitted run. The worker sends a scoped attempt and verifies its effect.](../guides/execution-flow.svg)

[Recover an admitted Python run](async-calls.md#recovering-an-admitted-run) · [Check the recovery tests](estate-recovery-matrix.md#verification-command) · [Diagram source](../guides/execution-flow.dot)

## A stage that no recovery can finish

A group revert stops when another writer changed the device after the switch. It sends no inverse, so the value of the other writer stays. The stage then stays `decided`. This is intended: the SDK cannot know which value is right, and the writer and its peers can hold different values. Until the stage ends, it keeps the devices of the group reserved, and a change of one of them through the same journal gets `bigip.lock.held`.

A person ends it:

1. Call `recover()` once more. It finishes each stage that lacks only a reply or a push. A stage that has no failure yet goes on to its next switch.
2. Read the changed objects on each device of the group, and the ConfigSync state. The `participants` of the status show which device switched and which was reverted.
3. Decide which value is right.
4. Call `close(id, actor, reason)`. It sets the stage to `partial`, and the journal keeps the actor and the reason. It changes no value and switches nothing: it only stops the runs that sent no change, which removes their locks and copies. It refuses with `bigip.lock.held` while a run or a push of the stage has no known result, because a late change can still arrive. A push that lost its reply stays in that state if another writer then changes the revision of the group. No operation ends that push yet.
5. Set the right value with a new change on one device, and push it to the group.

`a_person_ends_a_stage_whose_revert_stopped_for_another_writer` in [traffic.rs](../../crates/control/tests/traffic.rs) covers this. LAB-92 showed the state on a pair.

### A stage without a decision whose device does not answer

An abort before the decision stays in doubt while a device has a change without a known result: a change in place of its prepare, or the undo of one. If that device never answers again, no recovery finishes the stage. A person ends it with the same call, `close(id, actor, reason)`, after `recover()`:

- The stage becomes `partial`, with `decided` false. The journal keeps the actor and the reason.
- It sends no change and no undo. As for a decided stage, it only stops the runs that are not in doubt, which removes their locks and copies.
- The message of `first_failure` names each device whose result is not known and each device that keeps a change in place, with the objects:

```text
lab1 keeps the changes from before its switch: apm policy policy-item /P/portal_ent; the result on lab2 is not known: apm policy policy-item /P/portal_ent
```

- The run in doubt still holds its own device, because a late change can arrive there. When the device answers again, the `recover()` of the adaptor settles the run. The run then gives up its locks and copies, and sends no more changes, also when its plan has more steps. The status of the stage does not change.

`close` does not know whether a later `recover()` could finish the stage, so call `recover()` first. The tests are `a_person_closes_a_stage_whose_undo_has_no_result` and `a_prepare_without_a_result_does_not_go_on_after_a_person_closed_its_stage` in [estate_in_place.rs](../../crates/control/tests/estate_in_place.rs).

## A stage that ended with devices not switched back

A stage of separate devices ends as `partial` when one device refuses and the policy leaves the others, or when a switch back fails. The stage is final: it holds no device, and `recover()` does nothing more with it. The error of `commit()` names the devices, for example:

```text
lab3 refused after the decision; policy revert; not switched back: lab1, lab2; lab2 did not go back: <code>: <reason>
```

A device that did not switch can also keep a change. An access profile changes in place, before the switch, so with the policy `hold` or `retry`, or after an undo that failed, the error names the device and its objects:

```text
lab3 refused after the decision; policy hold; not switched back: lab1; lab3 keeps the changes from before its switch: apm policy policy-item /P/portal_ent
```

After a restart, `status(id)` gives the same devices: a participant with the phase `switched` in a stage that is `partial` was not switched back. A device that was already in the desired state has that phase too, but the stage changed nothing on it. A participant with the phase `refused` or `aborted` can keep a change in place from before its switch: the message of `first_failure` in the status names it, with its objects.

To finish:

1. Read the changed objects on each device in the list. A device whose switch back failed can have neither the old nor the new value, for example when another writer deleted the object.
2. Decide which value is right. An earlier device can depend on a later one, so correct the later devices first.
3. Set the value with a new change on each device, or with a new stage for them.

`a_device_that_does_not_go_back_stops_the_devices_before_it` in [estate_revert.rs](../../crates/control/tests/estate_revert.rs) covers the message and the state.

## Empty-plan recovery acceptance

Use the stage sequence group writer, independent participant, refused participant, then DNS. Set the independent participant's desired ratio to its starting value so admission records no units. Let the forward group converge and refuse the third participant before any of its changes reach the device. Confirm that the independent run is `Satisfied` and has no units, attempts, locks, winner, or creation claims. Require the exact original authority and request to match the participant in the durable estate.

A recovery may record compensation for the independent participant after a fresh ready preview finds that the stored checked edits still require no units. The journal must show no inverse run and no native writes to that independent participant. Change its reported ratio after this compensation check and reopen the coordinator. The earlier group inverse must wait without changing the group writer or sending a reverse push. Restore the original reported ratio, recover again, verify the exact reverse ConfigSync revision, and confirm the DNS path never moved. A `Satisfied` state with admitted units or any native attempt does not establish zero effects and must continue to hold compensation.

## Verification command

The audited group fixtures need private capabilities, which the overlays in [fixtures/overlays](../../fixtures/overlays) give. Run them with:

```sh
tools/test-overlay-fixtures.sh
```

The `hold` mode has no independent inverse, and the `full` mode has all the entries. Cargo shows a test without its capability as ignored. This matrix was verified by inspecting the audited fixture sources. The empty-plan follow-up passed the 24-case traffic suite with the opt-in overlay. The multiple-independent-inverse follow-up passed the 25-case traffic suite with the opt-in overlay. Multi-unit independent inverses remain open. Live multiple-independent-inverse qualification requires two independent writable authorities and an eligible following participant that can produce a definitive native refusal. A combined live DNS trial also needs an eligible independent GTM writer and scratch delegation.
