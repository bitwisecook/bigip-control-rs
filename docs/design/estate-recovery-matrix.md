# Estate recovery topology coverage

This matrix started with the Rust coordinator and checked execution paths at `9f638469`. Fixture entries use simulated native replies. Live qualification requires evidence from the intended carrier, build, role, and physical peers.

| Topology at coordinator restart | Required behavior | Coverage at the audit |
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
| One independent inverse with multiple native units, joined units, or a staged apply cycle | Require reviewed intermediate effects, restart boundaries and exact readback for the whole inverse before releasing group compensation | **Outside the qualified shape.** The independent direct admission and readback checks require the single-unit fenced form. |

## Empty-plan recovery acceptance

Use the stage sequence group writer, independent participant, refused participant, then DNS. Set the independent participant's desired ratio to its starting value so admission records no units. Let the forward group converge and refuse the third participant before any of its changes reach the device. Confirm that the independent run is `Satisfied` and has no units, attempts, locks, winner, or creation claims. Require the exact original authority and request to match the participant in the durable estate.

A recovery may record compensation for the independent participant after a fresh ready preview finds that the stored checked edits still require no units. The journal must show no inverse run and no native writes to that independent participant. Change its reported ratio after this compensation check and reopen the coordinator. The earlier group inverse must wait without changing the group writer or sending a reverse push. Restore the original reported ratio, recover again, verify the exact reverse ConfigSync revision, and confirm the DNS path never moved. A `Satisfied` state with admitted units or any native attempt does not establish zero effects and must continue to hold compensation.

## Verification command

The audited group fixtures require their opt-in private fixture capabilities. Use an exact fixture overlay containing the manual push, deferred writer, deferred group inverse, and independent inverse entries for the representative switch. Run the existing traffic suite with:

```sh
BIGIP_PRIVATE_CATALOGUE=/path/to/fixture-overlay \
BIGIP_CONFIG_SYNC_FIXTURE_CAPABILITY=1 \
BIGIP_DEFERRED_SWITCH_FIXTURE_CAPABILITY=1 \
BIGIP_DEFERRED_INVERSE_FIXTURE_CAPABILITY=1 \
BIGIP_INDEPENDENT_INVERSE_FIXTURE_CAPABILITY=1 \
cargo test --locked --offline -p bigip-control --test traffic
```

Also run the hold fixture with an overlay lacking the independent inverse entry and omit `BIGIP_INDEPENDENT_INVERSE_FIXTURE_CAPABILITY`. An unset fixture flag can skip the associated case. This matrix was verified by inspecting the audited fixture sources. The empty-plan follow-up passed the 24-case traffic suite with the opt-in overlay. The multiple-independent-inverse follow-up passed the 25-case traffic suite with the opt-in overlay. Multi-unit independent inverses remain open. Live multiple-independent-inverse qualification requires two independent writable authorities and an eligible following participant that can produce a definitive native refusal. A combined live DNS trial also needs an eligible independent GTM writer and scratch delegation.
