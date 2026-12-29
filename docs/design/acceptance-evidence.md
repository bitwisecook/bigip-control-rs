# Acceptance evidence

This matrix supports the [release checklist](../plan.md#acceptance-and-release)
and the [design milestones](layers.md#milestones). It lists each case that a
milestone names, the test that shows it, and the gap if there is none. The
review of 2026-12-25 is for the tag `bigip-control-v4`, commit `218f8066`, with
`bigip-shared-object-v6` and `bigip-connections-v1.2`. The tag before it is
`bigip-control-v3`, commit `e2c92f66`. The sections after the matrix keep earlier
results with their revisions.

The states are:

- **Fixture**: a test in this repository shows the case against simulated
  replies. It is not evidence of a device.
- **Live**: a lab record shows the case on BIG-IP 21.1.0.4 build 0.0.3. The
  [lab results](../lab-results/2026-12-23.md) have the details.
- **Partial**: some of the case has a test. The text says which part is open.
- **Gap**: there is no test, or no code.

## Read the evidence for the scope you need

Start with the release milestone and find the test or lab row for the requested operation. Read its build, carrier and role before using it as release evidence. Synthetic tests cover fixture behaviour. Use the named lab evidence for device qualification.

<a id="acceptance-evidence-flow-diagram"></a>

<!-- diagram: linked execution-flow -->

![The acceptance matrix follows the checked request from admission through native delivery, verification and recovery.](../guides/execution-flow.svg)

[Check the project plan](../plan.md#acceptance-and-release) · [Inspect estate recovery evidence](estate-recovery-matrix.md) · [Diagram source](../guides/execution-flow.dot)

## The tag `bigip-control-v4`

`218f8066` is batch forty-two (`20d1ca0f`) with three corrections: the clock of the
browser, a link to the fixtures in the check of the Swift package, and the type
definitions for the JavaScript manual. Only the clock is library code, and it
changes only the browser build. Thus a result of `20d1ca0f` counts for the tag,
except for the Wasm package.

About 3,000 files differ between `bigip-control-v3` and this tag, also in the core and
in each binding. Thus a result of `bigip-control-v3` does not count for this tag. It
only shows that the case passed before.

These parts pass on the tag:

| Part | Revision | Evidence |
| --- | --- | --- |
| Workspace tests, Clippy and the checks | `218f8066` | Pass on Linux x86-64. See [the checks](#checks-of-2026-12-25). Hosted: the [Rust workflow](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51670776671) on `20d1ca0f` |
| Tests of the bindings in the source tree | `20d1ca0f` | Hosted: [Management bindings](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51670776663) |
| Packages of all eleven languages, macOS arm64 | `218f8066` | Pass their installed tests in the lab, without a device. Go 1.27.5, Swift 6.4.4 and Node.js 26.15.1 |
| Packages, Linux x86-64 | `218f8066` | Ten pass their installed tests on a build machine: C and C++, Go 1.27.5, Java, JavaScript, Python, Ruby 3.3, Rust, Swift 6.3.3, Tcl 8.6 and Wasm. Kotlin did not run there. It passes in the [hosted run](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51670866052) of `20d1ca0f` |
| LAB-28, steps 1 to 6 | `20d1ca0f` | Pass on lab1 and lab2 as two separate devices, with one WAF policy, one Access policy and one LTM policy in each stage |
| LAB-28, short run: a commit under traffic, a refusal, and a stop with `recover` | `218f8066` | Pass on lab1 and lab2 over REST. None of 9,376 requests failed during the commit |
| Secrets | `20d1ca0f` | The lab found no invented secret in a view, a preview, an outcome, a journal, an error or a log |
| Python in LAB-28, from the installed wheel | `20d1ca0f` and `218f8066` | Passes on lab1 and lab2 |
| Each language on a device, from the installed macOS packages | `218f8066` | C, C++, Go, Java, Kotlin, Node.js, Python, Ruby, Rust, Swift and Tcl 8.6 and 9.1 pass on lab1. See [LAB-28](#lab-28) |

The rows of these lab runs are not in the [lab results](../lab-results/2026-12-23.md)
yet. The lab reported them on 2026-12-25.

These parts rest on `bigip-control-v3` or on a commit between the two tags, because
nobody repeated them:

| Part | Last pass |
| --- | --- |
| Failover of a pair that serves the changed WAF and Access policies | `83e13517`, with `asm-sync` disabled (G16) |
| Refusal of a WAF change by copy with `asm-sync` enabled, on a pair | `faeb5b90` (G16) |
| Swift and Wasm packages on Linux arm64 | `83e13517`. The other nine packages pass on `20d1ca0f` |

The [lab results](../lab-results/2026-12-23.md) name the revision of each other live
row. Many of these rows are older than `bigip-control-v3`. The matrix cites them as
evidence that BIG-IP accepts the case, not as a run of this tag.

These parts are open:

- No hosted run has the commit `218f8066`. The manuals failed on `20d1ca0f`. The same
  correction passes on [`6c842c6b`](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51682174664).
- No ConfigSync ran in LAB-28 on this tag, because lab1 and lab2 were not a pair.
- The restore of a device from a UCS, and the drain of an address, have no lab run.
- The known limits WB-125 to WB-130 of the [board](../../WHITEBOARD.md) apply. The lab
  saw WB-129 on `20d1ca0f`: on a device with AFM, the revert of a new virtual server
  needs `accept_irreversible()`.
- Go 1.26.11 and Go 1.27.4 refuse the static library on Linux with `disallowed LTO section
  ".llvmbc"`. Rust adds this section. Use Go 1.26.12, Go 1.27.5 or a later version.

## Summary

| Milestone | State | What holds it open |
| --- | --- | --- |
| 1. Contracts | Complete | Each binding over the C ABI releases a callback that the library refuses. Each binding checks the version of the native ABI. |
| 2. Vertical slice | Fixtures complete | Each language with a connection changes and reverts a pool member from its installed package on a guest (LAB-28). |
| 3. Operation breadth | Complete | The live records are complete. A rename and its use in one transaction pass live on `43187a54`. |
| 4. Mixed-driver policy release | Complete. The failover rests on `bigip-control-v3` | Steps 1 to 6 of LAB-28 pass on two guests, with one stage that changes an LTM rule, a WAF policy and an Access policy under traffic. LAB-89 shows the firewall-rule edit. A failover of lab1 and lab2 serves the changed WAF and Access policies with `asm-sync` disabled, and the preview refuses a WAF change by copy with it enabled (G16). The firewall-rule edit has a test from Python and from an estate stage (G8). |
| 5. Customer estate extension | Fixture | Each case has a fixture in Rust and in Python. The drain of an address has no lab check. |
| 6. Installed languages | Complete on macOS arm64 and Linux x86-64. One part rests on `bigip-control-v3` | On Linux arm64, Swift and Wasm have no pass on this tag. On a guest, each language changes and reverts a pool member from the packages of this tag, except Wasm, which has no connection. |
| 7. Estate boundaries | Complete, with two stated limits | LAB-03 to LAB-06 and LAB-92 pass. The program decides which DNS scopes to exclude (G9). A change of another writer between the last read and the inverse is lost, which is a stated limit. |

## Milestone 1, contracts

| Case | Evidence | State |
| --- | --- | --- |
| One lifecycle for a run: preview, admission, attempt, outcome | [slice.rs](../../crates/execution/tests/slice.rs), [prepare.rs](../../crates/execution/tests/prepare.rs) | Fixture |
| A write without a capability record is refused | [entries.rs](../../crates/execution/tests/entries.rs) `the_entries_of_a_dns_pool_are_qualified_for_one_build`, [ssh_secrets.rs](../../crates/execution/tests/ssh_secrets.rs) `the_public_catalogue_does_not_qualify_the_route` | Fixture |
| Durable submission: an equal request finds the same run, and another preview does not replace it | [slice.rs](../../crates/execution/tests/slice.rs) `concurrent_admissions_do_not_replace_a_run_with_another_preview` | Fixture |
| Registration and lifetime of a provider | A close with a call pending: [Python](../../bindings/python/tests/adaptor/test_callbacks.py), [Go](../../bindings/go/adaptor/native/callback_test.go), [Java](../../bindings/java/test/adaptor/AdaptorTest.java) and [JavaScript](../../bindings/js/test/adaptor/call.test.mjs). A late result: Python. A failed registration, as the [callback contract](async-calls.md#the-callback-abi) asks: [test_refused_registration.py](../../bindings/tests/test_refused_registration.py) for C++, Go, Java, Node.js, Ruby, Swift and Tcl, on Linux | Fixture. The Ruby test cannot see a leak of the small C record |
| Version of the wire protocol | Another version gives `bigip.protocol.version`: [lib.rs](../../bindings/protocol/src/lib.rs) `offline_protocol_previews_an_application_and_preserves_errors` | Fixture |
| Version of the native ABI, also with an old library in an installed package | [test_abi_version.py](../../bindings/tests/test_abi_version.py) changes the version in each package, and each binding refuses it | Closed (G1) |
| Protected resolver callback | [ssh_secrets.rs](../../crates/execution/tests/ssh_secrets.rs), [control slice.rs](../../crates/control/tests/slice.rs) `a_secret_is_not_sent_without_a_verified_transport_or_a_resolver` | Fixture |

## Milestone 2, vertical slice

| Case | Evidence | State |
| --- | --- | --- |
| The same pool from an archive, REST and tmsh | [slice.rs](../../crates/execution/tests/slice.rs) `archive_rest_and_tmsh_give_the_same_view`, [equivalence.rs](../../crates/adaptor/tests/equivalence.rs) | Fixture |
| Partial read | [slice.rs](../../crates/execution/tests/slice.rs) `an_incomplete_baseline_is_refused_before_anything_is_sent`, [load.rs](../../crates/adaptor/tests/load.rs) `nothing_is_proved_unless_the_source_is_whole` | Fixture |
| Aliases of a name | [load.rs](../../crates/adaptor/tests/load.rs) `tmsh_names_without_the_first_slash_are_full_and_an_interface_has_no_folder`, [loaded_views.rs](../../crates/control/tests/loaded_views.rs) `an_archive_completes_a_short_name_in_the_folder_that_it_states` | Fixture |
| Wider native footprint | [entries.rs](../../crates/execution/tests/entries.rs) `the_pools_of_a_wide_ip_are_written_in_order`, `a_change_of_one_member_keeps_each_other_setting_of_the_pool` | Fixture |
| Overlapping units and writers | [slice.rs](../../crates/execution/tests/slice.rs) `an_overlapping_writer_before_qualification_gives_stale`, `an_unsettled_device_run_holds_its_footprint_after_reopening_the_journal` | Fixture. Live in LAB-20 |
| A lock that went old and was taken again | [prepare.rs](../../crates/execution/tests/prepare.rs) `a_switch_after_a_steal_fails_as_a_whole`, `a_lock_near_its_expiry_is_renewed_before_the_next_unit` | Fixture |
| A submission that arrives after the cleanup of its run | [late_commit.rs](../../crates/execution/tests/late_commit.rs) delays a commit until another run cleaned up | Fixture |
| Lost reply, no second send | [slice.rs](../../crates/execution/tests/slice.rs) `a_lost_reply_of_the_commit_resumes_and_is_never_sent_again`, [faults.rs](../../crates/control/tests/faults.rs) `a_commit_is_never_sent_two_times_at_any_point` | Fixture. Live in LAB-20, LAB-46 and LAB-62 |
| Cancellation before and after admission | [test_async.py](../../bindings/python/tests/adaptor/test_async.py), [wait_test.go](../../bindings/go/adaptor/native/wait_test.go), [call.test.mjs](../../bindings/js/test/adaptor/call.test.mjs) | Fixture, in the source tree |
| Recovery in a new process | [new_process.rs](../../crates/execution/tests/new_process.rs) recovers a run after its first process ended. [journal_gate.rs](../../crates/execution/src/journal_gate.rs) uses separate processes for the lock | Fixture. Live in `estate-namespace-live-2026-12-21.txt` |
| The same edit from an estate stage | [control slice.rs](../../crates/control/tests/slice.rs) `an_estate_stage_runs_the_same_edit_on_each_device_with_the_same_preview` | Fixture |
| A source of the customer, with the write through REST | [control slice.rs](../../crates/control/tests/slice.rs) `a_customer_source_gives_the_same_view_and_preview_and_the_write_goes_through_rest`, [test_adaptor.py](../../bindings/python/tests/adaptor/test_adaptor.py) `test_a_customer_source_gives_the_same_view_and_preview_and_rest_writes` | Fixture. The Python case does not run from the installed wheel |

## Milestone 3, breadth of operations

The rows are the families of the [breadth matrix](api/conformance.md#breadth-of-operations).

| Case | Evidence | State |
| --- | --- | --- |
| Read, list and compare | [load.rs](../../crates/adaptor/tests/load.rs) `a_device_that_changes_is_read_again`, `a_whole_archive_proves_what_is_missing` | Fixture |
| Create, adopt, transfer and retire | [adopt.rs](../../crates/control/tests/adopt.rs) with the limit of a list of fields and the revert of a create under it, [creates.rs](../../crates/adaptor/tests/creates.rs), [estate main.rs](../../crates/orchestrator/tests/estate/main.rs) `retirement_rechecks_ownership_and_incoming_references_before_sweeping` | Partial. A claim can be given up and taken by another owner. A transfer in one step has no code |
| Patch fields, keyed collections and ordered lists | [entries.rs](../../crates/execution/tests/entries.rs), [adaptor rest.rs](../../crates/adaptor/src/codec/rest.rs) `the_irules_of_a_virtual_server_are_replaced_and_cleared_in_order` | Fixture for pools and DNS. The raw forms pass live in LAB-64 to LAB-69, and pool members over REST in LAB-86. A new DNS server passes live in LAB-81. An ordered firewall rule: [firewall.rs](../../crates/execution/tests/firewall.rs) |
| Replace, move scope, rename, share a dependency | [draft_order](../../crates/control/tests/draft_order/main.rs) `a_rename_copies_or_moves`, `two_objects_cannot_share_an_address_even_briefly` | Fixture. [rename.rs](../../crates/control/tests/rename.rs) commits the rename of a pool as one transaction over REST and tmsh, with its revert and a lost reply. Live on lab2 on `43187a54` |
| Publish, apply or import a policy or source | [cycle_paths.rs](../../crates/execution/tests/cycle_paths.rs), [copies.rs](../../crates/execution/tests/copies.rs), [cycle_revert.rs](../../crates/control/tests/cycle_revert.rs) | Fixture. Live in LAB-22 and LAB-23 |
| Install a certificate, a key or a data group file | [file_objects.rs](../../crates/control/tests/file_objects.rs) `a_new_certificate_goes_beside_the_old_one_and_a_profile_switches_to_it`, `a_data_group_takes_its_file_only_at_creation`, [device_files.rs](../../crates/control/tests/device_files.rs) for an upload | Fixture. Live in LAB-94. BIG-IP refuses another file for a data group that exists, so the preview refuses it too. An install needs an administrator with a shell. The entries in `cert-key-chain` of a client SSL profile have a fixture test ([options.rs](../../crates/execution/tests/options.rs) `the_certificates_of_a_profile_are_made_changed_and_given_back`). The RSA entry also follows `cert` and `key` (LAB-94), so a preview refuses a plan that gives both |
| Live traffic and controls | [slice.rs](../../crates/execution/tests/slice.rs) `an_operator_disable_after_admission_is_kept_by_a_new_attempt`, [estate main.rs](../../crates/orchestrator/tests/estate/main.rs) `estate_withdraws_publication_and_waits_for_drain_before_restoring_sites` | Fixture |
| Save, sync, fail over or restore | [config_sync.rs](../../crates/execution/tests/config_sync.rs), [traffic.rs](../../crates/control/tests/traffic.rs), [device_ha.rs](../../crates/control/tests/device_ha.rs), [restored_device.rs](../../crates/control/tests/restored_device.rs) | Fixture. A restore is a boundary for old baselines over REST and tmsh, with the limits in [layers.md](layers.md). A load of the saved configuration passes live on `f53dfe78` and `9a433da5`. The restore of a UCS has no lab run. Saves of a partition pass in LAB-18, and failover in LAB-70 on `7d65b683` |
| Run a task, make a snapshot, reset counters | [device_files.rs](../../crates/control/tests/device_files.rs) `encrypted_ucs_over_rest_requires_approval_and_proves_the_file_after_one_save`, [extensions.rs](../../crates/control/tests/extensions.rs) | Fixture. A reset of counters: [device_counters.rs](../../crates/control/tests/device_counters.rs), live in LAB-90 |
| Deploy a declaration | [declared_workload.rs](../../crates/control/tests/declared_workload.rs) | Fixture. Live in LAB-50 and LAB-51 |
| A direct edit that overlaps a declaration | [iapps.rs](../../crates/control/tests/iapps.rs) `ordinary_native_edits_respect_the_engine_ownership_marker` covers an iApp and an object that exists | Fixture. Live in LAB-80 for the Declarative API and a classic iApp, also for a new object in the folder of an application |
| Reserve or release an external resource | [allocation.rs](../../crates/execution/tests/allocation.rs), [control allocation.rs](../../crates/control/tests/allocation.rs), and from Python in [test_extension.py](../../bindings/python/tests/estate/test_extension.py) | Fixture |
| A mixed-driver path that qualifies, and one that is refused | [ordered.rs](../../crates/execution/tests/ordered.rs) | Fixture. Live in LAB-24 |

## Milestone 4, mixed-driver policy release

| Case | Evidence | State |
| --- | --- | --- |
| An LTM draft, a WAF copy and an Access copy in one prepare, switch and finish | [copies.rs](../../crates/execution/tests/copies.rs), [switch.rs](../../crates/execution/tests/switch.rs), [cycle_revert.rs](../../crates/control/tests/cycle_revert.rs) | Fixture. Live in LAB-23 |
| Foreign edit, a lost start of a task, an incomplete readback | [cycle_runs.rs](../../crates/execution/tests/cycle_runs.rs) `a_change_of_another_writer_that_waits_for_an_apply_refuses_the_plan`, [waf_runs.rs](../../crates/execution/tests/waf_runs.rs) | Fixture. Live in LAB-23, and in LAB-20 for the tasks |
| Qualified revert | [cycle_revert.rs](../../crates/control/tests/cycle_revert.rs), also `a_stage_of_two_devices_changes_both_policies_or_switches_the_first_one_back` | Fixture. Live for the WAF inverse in LAB-22 |
| The population that serves | HTTP reached the changed workload after a ConfigSync, in `estate-traffic-live-2026-12-21.txt`. In LAB-79 a client sent traffic through an Access profile and a WAF policy during a switch and a revert | Partial. LAB-28 did the same on two guests on `83e13517` and on `20d1ca0f`: open sessions stay, and new sessions meet the new policies. A failover of lab1 and lab2 serves the changed WAF and Access policies only with `asm-sync` disabled (G16). In that failover run, two requests of new sessions got no answer during the prepare, with no known cause |
| The source of a firewall rule, from Rust, a binding and an estate stage, in automatic and on-demand mode | [firewall.rs](../../crates/execution/tests/firewall.rs) covers Rust in both modes | Fixture. Live in LAB-89 in both modes, over REST and tmsh. [estate_firewall.rs](../../crates/control/tests/estate_firewall.rs) covers an estate stage, and [test_edits.py](../../bindings/python/tests/adaptor/test_edits.py) covers Python |

## Milestone 5, customer estate extension

| Case | Evidence | State |
| --- | --- | --- |
| A kind of the customer | [custom.rs](../../crates/estate/tests/estate/custom.rs) `a_kind_of_the_user_stays_in_a_snapshot_without_its_code`, [native_workload.rs](../../crates/control/tests/native_workload.rs) `a_composite_kind_expands_before_its_dimensions_and_names_its_origin` | Fixture |
| A placement rule | [rules.rs](../../crates/estate/tests/estate/rules.rs) `a_rule_of_the_user_gets_the_facts_of_the_change`, [placement.rs](../../crates/estate/tests/estate/placement.rs) `the_host_can_answer_all_questions`, and with the kind of the customer in [custom.rs](../../crates/estate/tests/estate/custom.rs) | Fixture |
| A brownfield naming policy | [extension.rs](../../crates/control/tests/extension.rs) `a_bound_name_stays_when_the_policy_or_its_facts_change`, `a_different_explicit_name_is_a_conflict_and_the_same_name_is_not`, `a_name_that_is_not_safe_is_refused` | Fixture |
| All the parts together, with no write in the preview | [extension.rs](../../crates/control/tests/extension.rs) `a_service_goes_from_the_kind_of_the_customer_to_a_named_device_change` | Fixture |
| An allocator: a race, a lost reservation reply, an allocation at execution, and a release after the drain | [allocation.rs](../../crates/execution/tests/allocation.rs) `the_loser_of_a_race_is_refused_and_gets_no_other_address`, `a_lost_reply_is_resolved_by_the_same_operation`, `an_expired_or_changed_reservation_stops_the_dependent_step` | Fixture |
| An allocation in an estate stage | [control allocation.rs](../../crates/control/tests/allocation.rs) `an_address_selected_at_execution_serves_and_is_released_after_a_drain`, `a_lost_reservation_stops_the_stage_before_a_device_changes`, `a_commit_in_doubt_exposes_nothing_and_the_address_can_go_back` | Fixture. No lab check of the drain |
| All the parts in Python: the kind and the rule, an allocator with its faults, the names and the drain | [test_extension.py](../../bindings/python/tests/estate/test_extension.py) with the program [extension.py](../../bindings/python/examples/estate/extension.py) | Fixture, from the source tree |
| A provider of another version | [allocation.rs](../../crates/execution/tests/allocation.rs) `a_different_provider_or_version_cannot_use_the_reservation` | Fixture |

## Milestone 6, installed languages

The table shows what the package helper proves for each installed package.

| Case | Evidence | State |
| --- | --- | --- |
| A transport of the caller | C, C++, Go, Java, JavaScript and Ruby run `test_driver.py` or a native fixture from the package. Python runs its whole test suite with the installed wheel | Closed |
| A secret provider | C, C++, Java, JavaScript and Ruby run `test_secrets.py` from the package. Python runs its secret tests with the installed wheel | Closed |
| Durable recovery with the journal opened again | [native.mjs](../../bindings/js/test/installed/native.mjs), the Go suite from a downloaded module, and the tests of the typed layer in the other languages | Closed |
| ABI mismatch | [test_abi_version.py](../../bindings/tests/test_abi_version.py) changes the version in each package | Closed |
| Teardown and reentrancy of callbacks | An exchange loads from the device that calls it in [Python](../../bindings/python/tests/adaptor/test_callbacks.py), [C](../../bindings/c/tests/adaptor/adaptor_test.c), [C++](../../bindings/cpp/tests/adaptor/adaptor_test.cpp), [Go](../../bindings/go/adaptor/native/callback_test.go), [Java](../../bindings/java/test/adaptor/AdaptorTest.java), [JavaScript](../../bindings/js/test/adaptor/call.test.mjs) and [Ruby](../../bindings/ruby/test/adaptor/wait_test.rb). C, C++ and Python show that the exchange is released after its last use. Go, Java and JavaScript close the adaptor in the exchange. [Tcl](../../bindings/tcl/tests/adaptor/test-driver.tcl) refuses the second call, because the exchange runs on the thread that waits | Closed. The package checks run these tests |
| Equality and hash of an endpoint across layers | [Python](../../bindings/python/tests/model/test_endpoint.py), [C](../../bindings/c/tests/model/kinds_test.c), [C++](../../bindings/cpp/tests/model/kinds_test.cpp), [Go](../../bindings/go/model/identity_test.go), [Java](../../bindings/java/test/model/KindsTest.java), [JavaScript](../../bindings/js/test/model/kinds.test.mjs), [Ruby](../../bindings/ruby/test/model/kinds_test.rb) and [Tcl](../../bindings/tcl/tests/test-tcl-binding.tcl) use one rule: the [endpoint rule](native-types.md) | Closed. The package checks run these tests |
| Retry classes of a partial batch | [test_errors.py](../../bindings/tests/test_errors.py) checks each item, and [test_error_matrix.py](../../bindings/tests/test_error_matrix.py) gives 22 faults of an exchange to each language | Closed. A failure before the send, and the tmsh, WAF and access routes, are in Rust only |
| Refusal of a wrong link | [Python](../../bindings/python/tests/model/test_kinds.py), [JavaScript](../../bindings/js/test/model/kinds.test.mjs) and [Ruby](../../bindings/ruby/test/model/kinds_test.rb) refuse an object or a key of a wrong kind. C, C++, Java and Tcl take a name only. The typed objects of Go have no test that the compiler refuses one | Closed in the source tree, except for the Go compiler test |
| Swift and Kotlin | `swift_package` and `kotlin_package` in [package-bindings.py](../../tools/package-bindings.py) | Closed. Linux x86-64, Linux arm64 and macOS arm64 in the hosted run of `83e13517`. See [the tag](#the-tag-bigip-control-v4) for `218f8066` |
| Hosted package matrix | The `packages` job runs only for a tag or by hand. See the [hosted results](#hosted-results) | All systems pass on `83e13517`. For `218f8066` there is no hosted run. See [the tag](#the-tag-bigip-control-v4) |

## Milestone 7, estate boundaries

| Case | Evidence | State |
| --- | --- | --- |
| A new coordinator before and after the decision | [control slice.rs](../../crates/control/tests/slice.rs) `a_coordinator_that_stops_before_the_decision_leaves_a_run_that_recovery_aborts` and the case after it | Fixture. Live in `estate-restart-before-live-2026-12-21.txt` |
| A group that needs evidence of sync | [traffic.rs](../../crates/control/tests/traffic.rs), with the [recovery matrix](estate-recovery-matrix.md) | Fixture, with the overlay below. Live in `estate-group-revert-live-2026-12-21.txt` |
| A compensation that keeps unresolved dependencies | [traffic.rs](../../crates/control/tests/traffic.rs) `grouped_revert_reopens_multiple_independent_inverses_in_reverse_order` | Fixture, with the overlay. Live in LAB-05. If one inverse fails, the SDK stops there, and the error names each device that was not switched back |
| Independent peers | [control slice.rs](../../crates/control/tests/slice.rs) `a_refusal_after_the_decision_switches_back_the_participants_that_switched` | Fixture. Live in LAB-03, LAB-04 and LAB-92. A group revert stops when another writer changed the object before the last read. A change after that read is lost |
| A delegated DNS and the cohort that serves | [traffic.rs](../../crates/control/tests/traffic.rs) `the_switch_of_the_wide_ip_moves_the_traffic_after_every_device` | Fixture. Live in LAB-06, with private records |
| A release strategy of the customer, and an operation provider | [application.rs](../../crates/orchestrator/tests/estate/application.rs) `a_strategy_of_the_user_moves_and_restores_traffic_as_a_built_in_one`, `a_stage_of_a_strategy_is_checked_before_it_can_run`, and [release.rs](../../crates/control/tests/release.rs) `a_stage_needs_each_peer_and_only_the_declared_objects` | Fixture, also from Python in [test_traffic.py](../../bindings/python/tests/estate/test_traffic.py) |
| One service through three estates | [release.rs](../../crates/control/tests/release.rs) runs the [same-service scenario](planning.md#prove-both-boundaries-with-one-service): `each_strategy_and_dispatch_moves_the_same_service`, `the_estate_and_a_direct_call_plan_the_same_change`, `a_delegated_folder_limits_the_control_and_a_wider_one_exposes_nothing`, `a_dns_that_cannot_tell_the_revisions_apart_is_not_a_control`, `a_new_process_resolves_the_stage_and_continues_from_its_record`, `the_service_borrows_the_policy_of_another_team_and_an_egress_path` | Fixture, also from Python in [test_traffic.py](../../bindings/python/tests/estate/test_traffic.py). The run from an installed wheel is open |
| Bounded dispatch of work | [parallel.rs](../../crates/control/tests/parallel.rs) `a_stage_works_on_no_more_devices_than_its_limit` for the devices of a stage, and [gate.rs](../../crates/execution/src/gate.rs) `units_with_separate_keys_run_together_and_the_same_key_waits` for the writes on one device | Fixture |

## Gaps

A gap closes with a test, or with a limit that the owner accepts and the
manuals state.

| ID | What is missing | What closes it | Proposed owner |
| --- | --- | --- | --- |
| G1 | Closed. The library exports the version of its ABI, and each binding refuses a library of another version. | The number goes up by hand, one time for each release | Chunk 5 |
| G2 | Closed. A test delays a commit until its run was cleaned up. | None | Chunks 1 and 2b |
| G3 | Closed. A test recovers a run in a new process. | None | Chunks 1 and 2b |
| G4 | Closed. The customer extension is complete in Rust and Python, and its tests run from the installed wheel. An allocator in Python is sync, because the estate transaction has no async form. | None | 7b |
| G5 | Closed. The install of a certificate and a key, and the switch of a profile to them, pass in LAB-94. A data group takes its file only at creation, and the preview refuses another one. | None | 3b |
| G6 | Closed. The reset of counters passes in LAB-90 over tmsh. REST has no route for it. | None | Chunks 1 and 2b |
| G7 | Closed. A direct edit of a declared object and a create in the folder of an application are refused. LAB-80 proves both. | None | 4b |
| G8 | Closed. The firewall-rule edit passes in LAB-89, and has a fixture from an estate stage and from Python. | None | - |
| G9 | Closed as a stated limit. The exclusion of DNS stays an input, because the SDK cannot know each client or record that uses an address. The [release guide](../guides/application.md#dns-that-the-release-must-not-move) says so. The tests of the strategy run from the installed wheel. | None | 7b |
| G10 | Closed. The installed packages run the tests of lifecycle, secrets, limits, cancellation, endpoints and links, and the fault table of an exchange with the retry class of each item. For Swift and Kotlin see G11. | None | Chunk 5, 7b |
| G11 | Closed. The packages of Swift and Kotlin run their tests, the fault table and the old-library check on Linux x86-64, Linux arm64 and macOS arm64 in the hosted run. | None | 7b |
| G12 | Closed. The tests that need an overlay were counted as passed without a check. The workflow now runs them, and Cargo shows a test without its capability as ignored. | See the next section | 7b |
| G13 | Closed. A change of a rule of an LTM policy together with the WAF policy that it uses made two drafts, and BIG-IP refused the second one. A plan now has one draft for each LTM policy: [cycle_revert.rs](../../crates/control/tests/cycle_revert.rs) `a_stage_changes_a_rule_and_both_policies_and_goes_back`, and LAB-28 step 1. An ordered plan with two drivers still has two drafts. | None | Chunks 1 and 2b |
| G14 | Closed. The fence of a run that ended refused or stopped after some units committed stayed on the guest. A recovery now removes it 300 s after the last commit: [ordered.rs](../../crates/execution/tests/ordered.rs) `a_stopped_run_gives_up_the_fences_of_its_prepare`, and LAB-28 step 6. | None | Chunks 1 and 2b |
| G15 | Closed. The Cargo packages of `24c1b82b` and `83e13517` did not build, because they left out `bigip-archive-rs`. On `e2c92f66` the package check builds the extracted archive in an empty folder. It passes in the hosted run and in the lab. | None | 7b |
| G16 | Closed. In a device group with `asm-sync` enabled, BIG-IP replaces the WAF configuration of the other unit after a change by copy. `e2c92f66` commits such a change without a warning. The preview now refuses it (WB-111): [cycle_revert.rs](../../crates/control/tests/cycle_revert.rs) `a_waf_copy_is_refused_where_a_device_group_synchronises_waf_policies`, and the lab on lab1 and lab2. | None | Chunks 1 and 2b |

## Fixtures that need an overlay

Some tests need a capability that no device has qualified. Cargo shows such a
test as ignored, with the capability that it needs. Without an overlay this
applies to 16 tests in [traffic.rs](../../crates/control/tests/traffic.rs), one in [onboarding.rs](../../crates/control/tests/onboarding.rs) and one in
[slice.rs](../../crates/execution/tests/slice.rs). A few tests need an overlay without a capability, thus no single mode
runs them all.

The overlays are in [fixtures/overlays](../../fixtures/overlays). The Rust workflow runs the three modes after the
workspace tests. To run them:

```sh
tools/test-overlay-fixtures.sh             # all the modes
tools/test-overlay-fixtures.sh sync-only   # one mode
```

| Mode | Capabilities | Passed | Ignored |
| --- | --- | --- | --- |
| None | None | 92 | 18 |
| `sync-only` | The config sync push | 97 | 13 |
| `hold` | And the deferred group switch and the deferred group inverse | 104 | 6 |
| `full` | And the independent inverse and the DO deployment | 106 | 4 |

Each test is run in one mode or more. The counts are for `slice` of the
executor and of the control crate, and for `traffic` and `onboarding`, on `218f8066`.

## Checks of 2026-12-25

These checks ran on `218f8066`, on Linux x86-64 with Rust 1.101.0.

| Check | Result |
| --- | --- |
| Workspace tests, all features | 1,646 pass, 0 fail, 19 are ignored. The 23 documentation tests pass |
| Clippy, format, `check-layers`, `check-errors`, `check-links` | Pass |
| The protocol crate for WebAssembly | `cargo check` passes |
| Overlay fixtures | Pass in the three modes above |
| Packages | All pass, without Kotlin and Tcl 9, which that machine does not have |

## Checks of 2026-12-24

These checks ran on `443981d4`, on Linux x86-64 with Rust 1.100.1.

| Check | Result |
| --- | --- |
| Workspace tests, all features | 1,347 pass, 0 fail, 20 are ignored |
| Clippy, format, `check-layers`, `check-errors`, `check-links` | Pass |
| Source-tree tests of C, C++, Go, Java, JavaScript, Python, Ruby and Tcl 8.6 | Pass. Python skips 2 of 198. TypeScript, Kotlin, Swift and Tcl 9 did not run there |
| Overlay fixtures, on `153655c3` | Pass in the three modes above |

The commit `24c1b82b` was a candidate until LAB-28 failed on it (G13). It changes one Swift test of `cc9fd2ee`. On
`cc9fd2ee`, on the same machine, 1,438 tests pass, 0 fail and 19 are ignored, with
the doc tests. Clippy, the format check, `check-layers`, `check-errors` and
`check-links` pass. On `24c1b82b`, the check of the Swift package passes with Swift
6.0.3 and 6.3.3 on Linux.

On `83e13517`, on the same machine, 1,477 tests pass, 0 fail and 19 are ignored,
with the doc tests. Clippy, the format check, `check-layers`, `check-errors` and
`check-links` pass. The Swift package passes with Swift 6.0.3 and 6.3.3, and the Wasm
package passes. The release candidate `e2c92f66` changes only the package tools. Its
new check of the Cargo package passes there too.

## Checks of 2026-12-23

These checks ran on `b19f4bef`, on Linux x86-64 with Rust 1.100.1.

| Check | Result |
| --- | --- |
| `cargo test --workspace --all-features` | All 987 tests pass. Six of them first failed on the machine, for want of clang-format 23.1.8, ruff 0.12.9 and the Perl module URI, and passed alone after the install. |
| `check-layers`, `check-errors`, `check-links` | Pass |
| Overlay fixtures | Pass in the three modes above |
| Hosted [Rust workflow](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51226510412) | Passed |
| Hosted [Management bindings](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51226510285) | Failed at "Check native Rust archive projections", so no later step ran |

Four Rust examples then failed the shared harnesses, because `dd0d1739` removed
the text that they print. The hosted Management bindings workflow passed on
`0d3f99b6` and on `7d65b683`, so that fault is gone.

On `78c208be`, on the same machine, all 1,115 workspace tests pass, and Clippy,
the format check, `check-layers`, `check-errors` and `check-links` pass. On its
parent `81e56dd9`, the source-tree tests of C, C++, Go, Java, JavaScript, Python,
Ruby and Tcl 8.6 pass. Kotlin, Swift and Tcl 9 did not run there.

## Release candidate verification

| Gate | Current evidence and next action |
| --- | --- |
| Published revisions and workspace | The steward confirmed both dependency tags and a clean, locked all-feature and all-target workspace check on `5aab2345`. On the integrated control SHA, confirm both sibling commits and run the [Rust workflow](../../.github/workflows/ci.yml), including workspace lint and tests, documentation and WebAssembly target checks. Retain the failing command, first failing test or job, and rerun result for any recovery. |
| Management bindings, manuals and packages | The steward confirmed the earlier manuals-coverage and GCC failures passed on `5aab2345`. Manuals run `50802112246` exposed a separate JSDoc 4.0.4 imported `Drivers` type failure. The published correction rendered the reference and resolved the Drivers link locally with JSDoc 4.0.4. The [hosted manuals job](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290802/job/156785986134) advanced to the Wasm reference and failed there. TypeDoc 0.28.15 with TypeScript 5.9.3 exited 4 for four public types referenced by `BrowserArchive`: `Device`, `RunStatus`, `Run` and `WaitOptions`. The published correction on `d7da7e86` maps all four browser types to their generated TypeScript pages. The steward rendered both TypeDoc references and checked all four links locally. See the hosted results below for each tested revision. Verify the [management workflow](../../.github/workflows/bindings.yml) and [package and manuals workflow](../../.github/workflows/packages.yml) on that same control SHA. Reproduce package checks in clean consumers with the built artefact and record package digest, public entry points, platform, runtime, commands and scope. Attach additional installed checks to milestone 6. |
| Terraform and Ansible | The steward independently verified local Terraform `3e431b22` and Ansible `fd4bf42c` against SDK candidate `98f83ffd`. Both repositories still need canonical remotes and current-SDK replay before these results can count toward published acceptance. Pin each published host separately and confirm its generated catalogue digest against the selected SDK. Repeat host fixtures and installed-provider or collection checks for import, preview, apply and journal recovery before booking live parity. Keep replacement, nested entries, generated writes and outstanding onboarding and engine cases open until they have matching evidence. |
| Live | Use the [lab inventory and reservations](../../WHITEBOARD.md#reservations) to align each run with its approved guest, objects and starting state. Capture exact build, role, carrier, operations, receipt and observations, including native effects, refusal, recovery and verified cleanup. Link preserved evidence and report pending journals and other retained resources to the steward. |
| Publication | Record the resulting remote revision of every accepted repository and rerun affected gates on those published revisions. Release remains open while any milestone or required acceptance check lacks evidence. The separate f5q-rs migration and then TypeScript work follow the rearchitecture gates. |

## LAB-28

This is the last lab run before a tag. For `bigip-control-v3` it ran on `83e13517`, and for
`bigip-control-v4` on `20d1ca0f`, with a short run on `218f8066`. Each run uses a clean clone, with the public capability records only. A private record or a local
patch makes the run invalid for this item.

It needs two guests with LTM, ASM and APM, a test client and a test server. The steps
name lab1 and lab3. lab3 is reserved, so the runs for `bigip-control-v4` used lab2 in its
place. lab2 now has the memory for these modules. Save the state of
lab1, then provision ASM and APM there. Go on when all daemons run and the swap
stays level. If lab1 cannot have both modules, stop and report it.

Open lab1 and lab3 as two separate authorities, without a group reservation. lab1
stays in its device group with lab2, so `Changes Pending` is expected there. Do not
push a ConfigSync and do not fail over during the steps.

Make the same objects on both guests in a scratch partition: a virtual server with
an LTM policy, a WAF policy and an Access profile. Give each guest an address of its
own in `traffic-group-local-only`, so that lab1 also answers as the standby. Switch
the learning of the WAF policy off. Otherwise traffic makes the policy builder store
changes that are not applied, and the SDK refuses with `bigip.cycle.pending`. Record
the build, role, carrier, receipt and audit log of each step.

1. In one stage, change a rule of the LTM policy, one setting of the WAF policy
   and one item of the Access policy on both guests. Send traffic to both during
   the stage, with one open Access session on each. Record which version of each
   policy each request met. By default the WAF policy switches to a copy, and the
   Access profile changes in place: the open sessions stay. If one ends, record its
   time next to the times of the units: on `24c1b82b`, lab1 replaced one session about
   14 s after the apply of the profile, and the cause is not known.
2. Send traffic to both guests again, with a new session and with the open ones.
   Expect the new policies on both. This step has no failover, because lab1 and lab3
   are not a pair. The failover that serves the changed WAF and Access
   policies ran on lab1 and lab2: it passes only with `asm-sync` disabled.
3. Repeat step 1 with new values, the release policy `revert` and lab1 first. Name
   the WAF policy that the LTM policy uses now, which is the copy of step 1. Let
   lab3 refuse after lab1 switched, for example with a monitor that another writer
   deletes after the prepare. Expect that both guests have the policies from before
   the stage, also the Access item of lab3, which changed in place before the
   switch (WB-091). Expect that the traffic of lab1 meets the old policies, and that
   the error says that no device keeps the change. Then repeat with the policy
   `hold`: the error names lab1 as not switched back, and the Access item that lab3
   keeps. Set both guests back.
4. With the policy `revert`, stop the coordinator before the decision, and recover in
   a new process. Expect that no guest keeps a change, also not in its Access profile
   (WB-093). Repeat with a guest that fails its prepare after the other one changed
   its Access profile, with the same result. Then stop the coordinator after the
   decision and recover. Expect all switches, and no second commit in the audit log.
5. On one guest, adopt a pool with the list `load-balancing-mode`. Delete the pool
   with tmsh. Make it again as the same owner with that field only, then revert.
   Expect that the pool goes away and that `claims` still shows the adoption with
   its list.
6. Wait 300 s after the last commit, and call `recover()` one more time on each guest.
   Then read the fences. Expect no open run in the journal, and no fence of a run that
   ended: committed, satisfied, not committed, refused, lost race or stopped. A fence
   stays only for a run that is in doubt or prepared, or whose draft is still to be
   removed. After a lost race, the fence of the winner stays. Remove the test objects
   and the modules that were added. Expect the first HA and sync state.

Use the packages of the hosted run on the candidate, not a build of the lab. With each
language that the lab host can run, read a pool, change the ratio of one member, and
revert. Record the digest of each package.

The result:

| Part | Revision | Result |
| --- | --- | --- |
| Steps 1 to 6 | `83e13517` | Pass on lab1 and lab3 |
| Languages, from the Linux x86-64 packages | `83e13517` | Python, Node.js, Java, Kotlin, Ruby, Go, Swift, Tcl, C and C++ pass on lab1 |
| Languages, from the macOS packages of the lab | `83e13517` | The same languages pass on lab1. All eleven packages, with Wasm, pass their own tests |
| Rust, from the Cargo package | `e2c92f66` | Passes on lab1. The package of `83e13517` did not build (G15) |
| Failover with the changed policies | `83e13517` | Passes on lab1 and lab2 with `asm-sync` disabled, and fails with it enabled (G16) |
| Steps 1 to 6 | `20d1ca0f` | Pass on lab1 and lab2, which were not a pair. `asm-sync` was disabled |
| Short run: commit under traffic, refusal, stop and `recover` | `218f8066` | Passes on lab1 and lab2, over REST with public records. A first attempt does not count, because other tests ran on lab1 at the same time. `recover` undid it on both |
| Languages, from the macOS packages of the lab | `218f8066` | All eleven packages pass their own tests. Twelve runs pass on lab1, with Tcl 8.6 and 9.1. Wasm has no connection |

The language run on `218f8066` used REST, public records and an account with the role
administrator. Each program read the ratio 2, set 5, read 5, reverted and read 2. tmsh
on the guest showed the same values. More than 300 s after the last commit, `recover()`
found all 24 runs committed, and none of the 24 fences stayed. The tools were:

| Language | Version |
| --- | --- |
| C and C++ | clang 21.0.0 |
| Go | 1.27.5 |
| Java | 27.0.1.1 |
| Kotlin | 2.5.0 |
| Node.js | 26.15.1 |
| Python | 3.14 |
| Ruby | 4.0.10 |
| Rust | 1.101.0 |
| Swift | 6.4.4 |
| Tcl | 8.6.19 and 9.1.0 |

Some programs of `bigip-control-v3` needed a change. The [upgrade guide](../guides/upgrade-to-v4.md) lists them.

No device check used the hosted macOS packages or the Linux arm64 packages. The lab
has no arm64 Linux host.

## Hosted results

| Control revision | Rust | Management bindings | Binding packages and manuals |
| --- | --- | --- | --- |
| `6c842c6b`, main after the tag | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51682174637) | [Failed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51682174667) at the check of Ruby on its oldest version | [Manuals passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51682174664). The package jobs were skipped |
| `20d1ca0f` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51670776671) | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51670776663) | [Failed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51670866052). See below |
| `e2c92f66` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51579502604) on the tag `bigip-control-v3` | Not complete on this commit. It changes no binding of `83e13517` | [Linux x86-64, Linux arm64 and the manuals passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51572117272). No Mac was free for the macOS job |
| `83e13517` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51556945490) | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51556945532) | [All jobs passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51557055224), also macOS arm64 |
| `24c1b82b` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51532707603) on `46f6c644`, which adds text only | Not complete | [Linux x86-64, Linux ARM and the manuals passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51530493154). No Mac was free for the macOS job |
| `443981d4` | Passed | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51482326520) | [Failed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51482643547): the version check of the bundle tool |
| `0d3f99b6` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51245741557) | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51245741391) | [Manuals passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51245741545). The package jobs were skipped |
| `7d65b683` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51250991172) | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51250991100) | [Manuals failed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/51250991142): the API coverage table has no `allocation` and `status`. The package jobs were skipped |

The run of the packages on `20d1ca0f` failed for these causes:

| Part | Cause | State on `218f8066` |
| --- | --- | --- |
| Manuals | The JavaScript manual had no type definitions of Node.js | Corrected in `9ed31db8`. No run of the manuals on this commit |
| Swift, on both Linux systems | The package test did not find its fixtures | Corrected in `20cf8a35` |
| Wasm, on both Linux systems | A load stopped, because the browser has no steady clock (WB-126) | Corrected in `218f8066` |
| Go, on Linux x86-64 only | That runner had Go 1.26.11, which refuses the `.llvmbc` sections of each Rust library. The arm64 runner had Go 1.26.12, and Go passed there | No fault of the SDK. Passes with Go 1.27.5 |
| macOS arm64 | No Mac was free | The lab built and tested the packages |

The macOS packages of `218f8066` come from the lab: `bigip-control-0.1.0-darwin-arm64.tar.gz`,
SHA-256 `a1d53edbe7064e7586a2d5104205701624085e85dad631a838495ccf315b9bc9`.

The packages of `e2c92f66` are the artefacts of its run:

| Artefact | SHA-256 |
| --- | --- |
| `bigip-control-packages-x86_64-unknown-linux-musl` | `b061cb45c728427c3355b25ceeba880da202187c2f1590f2e1a2b1910dee6e2c` |
| `bigip-control-packages-aarch64-unknown-linux-musl` | `5d54a9db25b5097c5f43f035ba0d31fd6b1f8a06d3c0951e55cee4110ee85079` |
| `bigip-control-manuals` | `f780d01e023c2363ba1fe868031f1a2d1fdee5aa68986ae291882711f28e80c4` |

The macOS packages come from the run of `83e13517`: `bigip-control-packages-aarch64-apple-darwin`,
`55c5cbd25b3304dbdf7f3701204101aeb6b0422c63a0df3289f09d9766485b03`. Its Cargo
package does not build (G15), so use the one of `e2c92f66`.

The next table records the 2026-12-21 13:36 UTC check of each published revision.

| Control revision | Rust | Management bindings | Binding packages and manuals |
| --- | --- | --- | --- |
| `3b93a691` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290971) | [Node catalogue timeout](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290906/job/156785986229) | [Failed in the Wasm TypeDoc step](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290802). The package jobs were skipped. |
| `deb05fc3` | [Failed in Clippy](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50805345315/job/156789552905) | [Failed in Check Rust builds](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50805345275/job/156789551794) | [Failed in Wasm TypeDoc](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50805345334/job/156789552472) |
| `d7da7e86` | [Failed on the HA fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806265882/job/156792703310) | [Failed on the Declarative workload fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806265823/job/156792703348) | [Failed in Tcl reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806265887/job/156792703637) |
| `dbbc6cf7` | [Failed on the HA fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806879800/job/156794803949) | [Failed on the HA fixture lint](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806879825/job/156794804012) | [Failed in Tcl reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50806880025/job/156794804691) |
| `f822b0ae` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50807990472) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50807990369) | [Failed in Tcl reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50807990408/job/156798538642) |
| `a0fb7929` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50808057053) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50808057040) | [Failed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50808056990) |
| `09f04b32` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809170569) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809170542) | [Failed in Tcl reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809170464/job/156802544207) |
| `e2615274` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809670169) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809670255) | [Failed in Python archive reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50809670280/job/156804272755) |
| `c7645990` | [Passed](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50810160699) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50810160746) | [Failed in Python archive reference validation](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50810160755/job/156805933132) |
| `a89185ab` | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50812150331) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50812150367) | [Pending](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50812150264) |

Both `deb05fc3` failures report `clippy::too_many_lines` in
`grouped_revert_reopens_multiple_independent_inverses_in_reverse_order` in
`crates/control/tests/traffic.rs` (172 lines against a limit of 100). Preserve
the restart, reverse-order and dispatch assertions when shortening the
fixture. Rerun its exact-build case and locked all-target Clippy before
checking both hosted workflows on the correction SHA.

The `d7da7e86` Management bindings job reports
`clippy::struct_excessive_bools` on the test-only `Appliance` in
`crates/control/tests/declared_workload.rs`. The corrective fixture keeps the
lost-reply, property readback and member-attribution assertions. Rerun the
targeted suite and default-feature all-target Clippy. The steward replayed
both strict CI Clippy selections, five Declarative tests, the 25-case HA
overlay and the hold-only fixture before publishing both corrections at
`f822b0ae`.

The `d7da7e86` and `dbbc6cf7` manuals jobs rendered both TypeDoc references,
then `make docs-native` exited 2 with missing `Profile.html`. A focused
Tcl 8.6.19 replay confirmed that the object reference selects four missing
Tcl class pages: `Profile.html`, `DnsServerVirtual.html`, `FirewallPolicy.html`
and `WafPolicy.html`. The accessor descriptions exist in `Adaptor.html`.
The correction published at `e2615274` links the four Tcl entry points to
the generated adaptor methods, with all ten object destinations verified
locally. Hosted runs on `e2615274` and `c7645990` advanced to a missing
`bigip_control.transport.SCF.html` reference. The steward published
`a89185ab` after verifying that all three Python archive pages link to the
`bigip_control.ArchiveDriver` class generated by Sphinx 8.2.3. The next hosted
manual failed on three stale Rust targets. Revision `1fac6122` corrected the
REST, tmsh and archive destinations after checking all links across 25,577
Rust reference pages. The [hosted job on that revision](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50814863521/job/156822105331)
rendered 137 manual pages and 255,849 reference pages, then failed in the
coverage inventory on a public Rustdoc glob. Revision `dd9c3647` corrected
re-export resolution and stale proof selectors. The locked local replay
verified 76,017 inventory entries, 8,241 scripted REST requests and 44 Rustdoc
proof targets. The first strict hosted replay then stopped on three pre-existing
archive Rustdoc warnings. Archive `e91d7b5` fixes those documentation links and
is published under `bigip-connections-v1.1`. The strict locked local archive
HTML and full 25-package inventory builds passed on the updated pin.
The [hosted manuals build](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50828078252/job/156867870032)
and [Pages deployment](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50828078252/job/156882382019)
passed on `d9b73c40` after correcting nine generated proof destinations and
five corresponding labels. HTTPS runtime reports and full package/platform
qualification remain open.

The [Management bindings job on `3b93a691`](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50804290906/job/156785986229)
hit the 180-second deadline in the first Node route-target fixture on Ubuntu
with Node 26.15.0 and the debug bridge. The same checker passed all 5157
templates in 127.46 seconds on macOS ARM64 at `3b93a691` with Node 26.15.1
and the release bridge. The steward reproduced the serial timeout on
`c7645990` with its locked debug bridge. Preserve the full catalogue and
both JavaScript and TypeScript paths on Node 18 and 26 in the CI replay.
The four-client replay verified all 5157 exact targets for each runtime and
source-form combination in 121.75 to 138.12 seconds on macOS ARM64 with the
locked debug bridge. A deliberate mismatch still failed. The hosted batches on
[`57899698`](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50813842526/job/156818589939)
and [`1fac6122`](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50814863079/job/156822102715)
reached 918 and 919 of 1,290 requests when the 180-second deadline expired.
The four Node-only cases now allow at most 360 seconds per client. Other clients
keep the 180-second default. All four Node 18/26 JavaScript and TypeScript
variants matched all 5,157 targets locally in 121.18 to 122.31 seconds with the
locked debug bridge. An explicit short deadline and a deliberate mismatch still
failed. Hosted `3be7238c` passed the offline catalogue stage and advanced to a
later Node step that invoked retired test files. Revision `088563fd` uses the
current eight layered native test files. Both Node runtimes passed 36 cases
locally without skips, and the TypeScript entry ran successfully. Full hosted
Management binding acceptance remains open.

## Workspace replay

The strict locked all-feature workspace replay on `3be7238c` with both
verified sibling pins passed all 855 tests. All-target all-feature Clippy and
Rustfmt also passed.

On published `a0fb7929`, the locked all-feature workspace run passed 833
cases directly. The four targets initially blocked by the local socket
sandbox passed another 18 cases on the same binaries with localhost
permission. On published `09f04b32`, a single locked offline all-feature
workspace run with socket permission passed all 854 tests. Full all-feature
all-target strict Clippy and all 854 workspace tests passed on `c7645990`.

## Targeted package and fixture checks

| Scope | Revision and result |
| --- | --- |
| C and C++ on macOS ARM64 | The release package helper passed on published control `3b93a691`, with Rust 1.100.1, Apple Clang 21, and sibling commits `0bb9549f` and `5559b052`. Three clean C consumers compiled against the extracted headers and linked the packaged static library for adaptor transactions, secret resolution and transport callbacks. Fixtures exercised lifetime, cancellation, recovery, redaction and structured refusal. A bridge request for protocol version 999 returned `bigip.protocol.version`. The C/C++ tarball SHA-256 was `634a2bacf894ec29d03e1156c52f31b596624f78537235ae0ef7d76d890408af`. Incompatible native ABI negotiation, other platforms and replay on the selected release revision remain open. |
| Go on macOS ARM64 | The installed native adaptor suite passed 29 top-level cases on candidate `98f83ffd` with Go 1.27.5. The installed bridge request and loopback HTTPS driver checks also passed. The steward independently replayed the installed checks and published the isolated header discovery and Go environment fixes at `dbbc6cf7`. Other package platforms are open. |
| Software install recovery | The steward independently replayed 18 software and onboarding tests and strict targeted all-feature Clippy for the receipt fix, published at `0d3afd45` and recorded in `e9bcbb99`. Live file custody, install effects, writer exclusion and reboot remain open. |

## Accept interrupted onboarding evidence

Before you place a workload, use the [onboarding guide](device-onboarding.md)
to check the device. Keep the original request ID and [journal](../glossary.rst#term-Journal).
Use the result of that run to decide which [workload prerequisite](../guides/binding-workflows.md#give-the-estate-evidence-for-the-selected-workload)
still needs evidence.

- **Expired management credential.** First contact distinguishes explicit
  expiry, a verified login and an unconfirmed response. Review a replacement
  for the configured account and verified HTTPS origin. The durable run
  records possible submission before the write. On recovery it checks only
  the replacement credential. An acknowledged change and a verified login
  can give `committed`. After a lost acknowledgement, a verified replacement
  login gives `satisfied` without write attribution. An unconfirmed login
  keeps the run in doubt. The
  [first-contact fixture](../../crates/control/tests/first_contact.rs)
  `the_expired_password_change_is_durable_and_an_uncertain_send_is_never_replayed`
  asserts one password change request across these cases.
- **Provisioning restart.** Wait for exact module-level readback, MCP running,
  and the configuration and provisioning readiness flags. A recorded
  acknowledgement plus that evidence can give `committed`. A lost
  acknowledgement or a legacy receipt can settle as `satisfied` when the
  same evidence returns. While the level or readiness is unconfirmed, the
  run can stay in doubt. The
  [provisioning fixtures](../../crates/control/tests/baseline.rs)
  `acknowledged_provisioning_waits_for_applied_level_and_configuration_readiness`
  and `lost_provisioning_reply_is_recovered_by_readback_without_replay`
  assert one native command.
- **Declarative Onboarding acknowledgement.** Reopen the original run on
  the recorded appliance and build. Poll the task ID from the POST receipt.
  A missing task ID, a changed appliance or a failed task with possible
  effects can keep the run in doubt. A successful named task can give
  `committed` with an `incomplete` native audit. Read back the specific
  settings the next stage needs. The
  [DO recovery fixture](../../crates/control/tests/onboarding.rs)
  `recovery_after_restart_uses_only_the_task_id_from_the_post_reply`
  checks one POST. The separate `qualified_deployment_settles_through_the_public_run_api_after_restart`
  uses an [overlay](#fixtures-that-need-an-overlay) and reopens without
  resolving the protected declaration again.

An unsettled device-wide run holds its [execution scope](execution-contracts.md#leases-claims-and-fences).
Once it settles, refresh the readiness of the exact member and services that
the estate step needs. Use the [lab results](../lab-results/2026-12-23.md) for
LAB-27 first contact and LAB-09 module provisioning. Match the requested
interruption, carrier and build before using those records as recovery evidence.
The scoped [DO live record](#lab-evidence) covers an acknowledged NTP task after a lost
task read. Keep evidence for a lost POST acknowledgement, additional native
effects and exclusion of independent writers open.

## Installed coverage for the later TypeScript design

The installed JavaScript smoke test reopens a committed run by its known run
ID. Separate checkout tests cover post-admission cancellation. The later
TypeScript installed tests still need request-ID recovery after cancellation
or a lost acknowledgement, with device-effect counts and no secret
re-resolution where applicable, through both onboarding and workload. They
also need narrowing of onboarding readiness, workload preview or outcome and
structured errors from unknown values, invalid option refusal, and exact
counters above 2⁵³.

## Lab evidence

The private evidence store is `~/src/bigip-extract/extract-21.1.0.4/device-branch/`.
Relevant records for BIG-IP 21.1.0.4 build 0.0.3 include:

| Record | Scope |
| --- | --- |
| `estate-traffic-live-2026-12-21.txt` | Native workload, failover, one ConfigSync push with a dropped reply, recovered receiving revision and HTTP to the expected backend. |
| `estate-restart-before-live-2026-12-21.txt` | Pre-decision abort after coordinator death, peer reservation release and zero pushes. |
| `estate-namespace-live-2026-12-21.txt` | Same-host journal exclusion with separately launched SDK processes, one-push recovery and restored admission on the two peers. |
| `estate-group-revert-live-2026-12-21.txt` | Real group switch and reverse push with a fixture following-participant refusal, reopened readback and isolated pair cleanup. |
| `workload-stage-config-sync-ansible-2026-12-21.txt` and `workload-stage-config-sync-terraform-2026-12-21.txt` | Scoped host-path evidence for native workload staging and manual ConfigSync. |
| `lab3-offline-activation-2026-12-21.txt` | Licensed a separate standalone BIG-IP using offline activation. Verified isolated management, disabled phone-home, no default routes and a clean rollback snapshot. |
| `do-positive-settlement-live-2026-12-21.txt` | One acknowledged DO NTP POST on standalone lab3, named-task read loss, reopened journal, same-task settlement, native timezone effect and stored declaration ownership. Verified package cleanup and exact restored saved hashes. Saved effects beyond NTP and independent-writer exclusion remain open. |

### Standalone HTTPS walkthrough preflight

BTL2-FOOTPRINT-002 verified that the two pinned management routes reached
the same physical member on BIG-IP 21.1.0.4 build 0.0.3. The read-only run
verified a standalone configuration, the saved baseline and an empty native
transaction list. It established absence of the exact demo certificate, key,
listener, virtual address, client SSL profile, pool and node. It read only
identity and safe key metadata. Both management routes closed.

This preflight qualifies the exact named reads. The walkthrough still needs
fresh evidence before changes, checked file installation and removal, a
serving HTTPS listener and captures from that live run.

### Native certificate import and removal

BTL2-CERT-002 installed one synthetic public certificate on a standalone
BIG-IP 21.1.0.4 build 0.0.3 through a pinned management session. Native
readback confirmed the checksum and object ownership. A separate guarded
operation on the same member removed the certificate. The final read
confirmed that the certificate and staging file were absent. The saved
configuration fingerprints matched the baseline before and after the cycle.

### Checked SDK certificate install

BTL2-PERLEG-001 installed one synthetic public certificate on a standalone
BIG-IP 21.1.0.4 build 0.0.3. The lab used a private qualification entry and
a pinned management carrier. The SDK recorded one possible send before
the device change. The reopened journal identified the same run and
attempt as committed. Readback confirmed the expected checksum and
ownership state. The owned staging directory was absent after the change,
and the management forwards closed.

The result qualifies this install for the tested build, role, carrier and
fixture. Checked removal and the private-key and profile lifecycle remain
open. The connected Getting Started walkthrough also requires verified
client HTTPS and captures from that run.

### Checked SDK certificate removal fixture

A closed fixture exercised checked removal of one synthetic public
certificate. The same saved attempt joined one possible-send record,
one acknowledged remove and separate command and forward closures.
Reopening the journal returned a committed run and exact named absence.

An already absent target, changed checksum or different scope sent no
remove. An in-use response refused the change. A lost reply or unknown
forward closure left the attempt in doubt after one send. Both cases
kept the original run for recovery and sent no second remove.

Live checked removal remains open. A separate lab reconciliation
confirmed exact named absence after native cleanup of the checked
install. The original native delete acknowledgement remains unresolved.

### Protected public input staging

BTL2-PUBSTAGE-001 sent 25 public test bytes once through a pinned SSH
carrier on standalone BIG-IP 21.1.0.4 build 0.0.3. The sender verified
the accepted principal, owned stage and readiness in the same live
session before sending. Native readback matched the expected byte count
and SHA-256. The same stage was retired. The command exited successfully
and a separate check confirmed that the owned forward had closed.

The only device effect was temporary staging. The live key metadata
read so far confirms absence for the exact named target. A positive
typed key read and checked private-key installation and removal on the
device remain open.

### Protected key operation fixtures

A simulated install obtained synthetic data from one scoped in-memory
resolver and used the protected shell input. The fixture joined intent,
stage retirement, exact key metadata and the acknowledged SDK attempt.
The retained captures passed the material scan.

A separate checked removal fixture used the matching named metadata.
It sent one remove, joined both closures and verified absence after
reopening the committed run. Already absent, stale and wrong-scope
cases stopped before the remove. The in-use response refused the change.
Uncertain command or forward closure kept the same attempt in doubt.

The connected HTTPS walkthrough still needs a verified client response
and matching browser, BIG-IP web UI and SCF captures from one live
deployment.
