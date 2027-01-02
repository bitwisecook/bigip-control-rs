# Implementation work in dependency order

[Start here](../implementation.md) · [Decision order](../cars.md) · [Test contract](conformance.md) · [A01 to A65](../review.md#acceptance-scenarios)

Apply [I00](../implementation.md#invariants-for-every-change) to every row. Each row is a work assignment. Read the corresponding contract and test first. Split a large row by its named subcases or one provider, language or engine at a time. Close it only when every required subcase has evidence. All rows start open. A linked review ID designates its primary test owner. Run it again wherever a later change could break it.

## Repository map

The design was checked against the public SDK source on this branch and [main revision 532cc4a7b](https://github.com/bitwisecook/bigip-control-rs/tree/532cc4a7b3c465d87ced6f774cc0964cd0f8d47558feefa3a456061b9a1ca228). Source links below are existing starting points. Names in the task tables that end in `.rs` without links are proposed modules or test targets. Check the target's [layer rules](../../../../tools/check-layers.py) before creating dependencies.

| Area | Starting point | Boundary to preserve |
|---|---|---|
| Estate model | [Estate](../../../../crates/estate/src/lib.rs), [placement](../../../../crates/estate/src/snapshot/mod.rs), [provider tests](../../../../crates/estate/tests/providers.rs) | Pure portable types, selection and relationship validation. No appliance client |
| Application | [Native](../../../../crates/application/src/native.rs), [inputs](../../../../crates/application/src/native/inputs.rs), [association](../../../../crates/application/src/association.rs), [baseline](../../../../crates/application/src/onboarding.rs) | Native lowering, references and engine-specific checks. Application and estate are sibling layers. Neither imports the other |
| Single-device planning | [Planner](../../../../crates/planner/src/lib.rs), [lifecycle](../../../../crates/planner/src/lifecycle.rs) | Keep native ordering and field protection. No estate scheduler here |
| Device execution | [Adaptor](../../../../crates/adaptor/src/port.rs), [execution](../../../../crates/execution/src/lib.rs), [allocation](../../../../crates/execution/src/allocation.rs) | Reuse qualified effects, readback, attempt identity and allocation semantics |
| Coordination | [Plan](../../../../crates/orchestrator/src/estate/plan.rs), [placement](../../../../crates/orchestrator/src/estate/placed.rs), [coordinator](../../../../crates/orchestrator/src/estate/coordinator.rs) | One graph, one bounded reducer. Extend typed data at this layer. Keep device I/O behind existing ports |
| Storage | [Journal](../../../../crates/journal/src/lib.rs), [durability adapter](../../../../crates/orchestrator/src/estate/durable.rs) | Durable conditional history and exclusions. Existing terminal execution claims do not replace long-lived allocation and consumer records |
| SDK | [Public surface](../../../../crates/control/src/lib.rs), [placement bridge](../../../../crates/control/src/workload_placement.rs), [blocking API](../../../../crates/control/src/blocking.rs) | Compose application, estate, executor and optional clients here. Share the decision logic across sync and async calls |
| Language surface | [Protocol](../../../../bindings/protocol/src/lib.rs), [binding inventory](../../../../bindings/README.md), [binding tests](../../../../bindings/tests/test-bindings.sh) | One public contract, real customer handlers in each runtime, per-operation qualification |

### Existing traps

- `VirtualTransaction::apply` can drive multiple changes. Its failure path calls rollback. Extract bounded transitions before exposing the new driver. A single call to the existing whole-plan method cannot implement a host pause or cross-owner recovery boundary.
- `verify_barrier` examines earlier steps in a list. A list prefix cannot encode the selected group, independent sites, owner prerequisites and late outputs. Keep the native safety checks while applying them to explicit edges. Classify live service tests separately.
- `Plan::for_placement` cannot turn incomplete observations into proof. Caller-supplied placement remains a proposal. A valid plan does not establish write authority.
- The current coordinator step states, adaptor outcomes and AS3 task states have different meanings. Translate at the [unit boundary](../integration.md#deployment-outcomes). Do not declare a pending device task successful because it has an ID.
- The local journal is Unix-specific. Never substitute volatile memory for a missing durable implementation on a write path. Tests may simulate durable state through a crashable fake.
- Do not push new dependency edges sideways to share records. Keep portable records in the lower layer or translate them in the SDK composition layer. Existing application and estate records have overlapping names.

## Pilot 1. Read-only investigation

Build against [compilation](compiler.md), [inventory](../inventory.md), [vendor facts](../vendor-catalogue.md) and [CARS](../cars.md). Use `crates/estate/src/` for pure estate modules and `crates/estate/tests/estate_contract.rs` for the first test target. Put SDK integration under `crates/control/tests/estate_pilot.rs`.

| Task | Needs | Deliver and test first | Primary cases |
|---|---|---|---|
| T00 | None | Add a data-driven fixture loader and call recorder. Load the [fixture data](cases.json), assert unique IDs, validate declared traces, reject unknown actions and count forbidden calls. Prove an unexpected extra write fails the harness | Fixture integrity |
| T01 | T00 | Add `definitions.rs` and a strict input reader. Parse all example streams, preserve source paths, resolve pins and assignments. Reject duplicate keys, unknown fields, wrong owner and reused pin with new content. Add Help without editing Store | A43 |
| T02 | T01 | Add `composition.rs` and `contracts.rs`. Resolve typed requirements, function dependencies, constructor slots and overrides. Compare the two TLS forms and a monitor. Reject an unauthorised override and a read handler requesting a mutation | A04 A18 |
| T03 | T02 | Add `inventory.rs` and scoped reader fixtures. Implement staging, conditional publication, coverage and cursor binding. Cross-grant tests assert zero leaked rows, IDs, counts or continuation reuse | A21 A22 A23 A24 A38 |
| T04 | T03 | Add `vendor.rs` with effective field provenance and build qualification. Compare inherited and explicit values, then introduce a custom object with a factory name and a mixed-build capture. Never infer ownership | A19 A20 A25 A26 |
| T05 | T03 | Extend estate placement and path checks. Validate stock, supplied and worker-proposed selections through one function. Reject wrong site, shared failure domain, wrong source path or incomplete capability with zero permits | A16 A17 A27 |
| T06 | T02 T05 | Add `graph.rs` under the orchestrator estate module. Represent typed steps, joins, shared closure, effects and stable order. Rename tiers and reorder pages without changing the graph. Fail a cycle and a missing pack with source paths | A46 A57 A60 |
| T07 | T04 T06 | Add `consistency.rs` and the SDK projection bridge. Produce expected facets independently from result rows. Compare a pair to desired behaviour, per-member values and relations. Emit CARS diagnostics even when both peers agree on a wrong value | C01 C02 C03 C04 |

**Exit.** Load a hand-managed pair, inspect it without ownership, render read-only Shop 1, rename and rebuild a member, restrict visibility and resume. Assert zero mutation calls, including allocation. Another tester must be able to reproduce the effective-field comparison using the captured fixture. Record gate 1.

## Pilot 2. A complete local deployment

Use [driver](driver.md) and [execution](execution.md). Place the reducer tests in `crates/orchestrator/tests/estate_driver.rs`. Run the existing execution and coordinator regressions beside them. Keep the tests independent of Control Offsite.

| Task | Needs | Deliver and test first | Primary cases |
|---|---|---|---|
| T08 | T07 | Implement the versioned run, event deduplication, claims, outbox and conditional commit adapter. Inject every crash in the [matrix](execution.md#crash-and-change-matrix). Restart with another process. A stale conditional update sends nothing | A41 |
| T09 | T08 | Extract `decision.rs` from the coordinator. Implement event validation, exact success sets, eligibility, one proposed action, pause, clock and budgets. Test terminal and ambiguous responses twice, then a late output. No automatic follow-on send | A13 A62 A63 A65 |
| T10 | T02 T08 | Wire subject, child, alias and native name resolution to the binding store. Preserve leading zeroes, parent identity and a group name across failover. Reject ambiguous reverse mapping. Repair only a failed mirror | A07 A08 |
| T11 | T09 T10 | Extend allocation with stable slot lookup, conditional reservation, inspection and compensation. Race the final IP, lose a reply, restart without free capacity and replace a provider. Prove one external right, one owner and a reusable reverse index | A05 A06 A39 A45 |
| T12 | T09 T11 | Add `shared.rs`. Test each installation mode, transitive owners, exact reuse, single-flight owner claim, promotion and pending edge fencing. Fail WAF after HTTP success. Assert zero Shop configuration attempts and zero HTTP deletes | A03 A15 A51 |
| T13 | T07 T12 | Lower Shop 1 through native inputs, tables, bridges and the SDK placement bridge. Validate monitor, pool, TLS profile, WAF bridge, virtual, group delta, save and both peer states. Inject unowned sync content and failed policy apply | A50 C05 |
| T14 | T13 | Add the public session and direct loop, scoped explanation and controlled dispatch. Execute the full pair trace, including conditional external A and final report. Restart at each action. Compare direct and manually advanced results. Race a new desired head at settlement | C06 C07 C08 C09 |
| T15 | T14 | Expose the first [language pilot](../bindings.md#first-qualification-milestone). Build a native Python reader, reopen an interrupted Rust allocation, reverse directions, turn the stock module off and rerun. Check installed-package APIs | A14 |

**Exit.** Supply the actual scoped grants and qualification records to a lab harness separately. Compare the intended pair projection with the observed one and test failure, restart and failover. Verify the one-call path can finish without a broker, separate daemon, host probe or controller callback. Record gate 2 only with the named evidence.

## Pilot 3. All workloads and four estates

Use [one graph](compiler.md#construct-the-graph), [per-device views](../examples/device-views.md), [routed topology](../examples/four-tier.md) and [extensions](extensions.md). Each row's first run uses deterministic sources. Attach live vendor evidence separately.

| Task | Needs | Deliver and test first | Primary cases |
|---|---|---|---|
| T16 | T14 | Expand `onboarding` assignments into independent, group and member-local operations. Test verify, converge, bootstrap and replacement. A rebuilt member loses proofs. Keep external T3 outside the write set | A02 A44 |
| T17 | T16 | Render the full 3 by 4 selection matrix, private services, aliases, eligible sites, certificate inputs and source restrictions. Compare the [expected counts](conformance.md#shape-oracle) and actual authority and member keys. Include floating and remote-private variants | A01 A48 A49 |
| T18 | T17 | Implement placement-dependent output consumption, lookup joins and successor candidates. Test same-site socket selection separately from group completion. Split a group, remove a relationship and change only the attachment generation | A09 A58 A59 C10 |
| T19 | T18 | Implement routed T3 dependency validation, priority, source identity and reverse adjacency. Inspect both pair alternatives. Reject direct fallback, incorrect return hop and T2 automap with zero T3 writes | A35 |
| T20 | T17 | Deliver endpoint reader batches behind the registry. Run reorder, replacement, denial, incomplete page, gap and duplicate tests for each. Change only East EC2 membership. Show no continuous SDK activity | A11 A12 |
| T21 | T12 T17 | Deliver DNS, certificate, custody and rotating shared projections. Exercise challenge, interrupted orders, block-list refresh, tracked and fixed consumers, peer disagreement and protected retirement | A10 A33 A34 |
| T22 | T18 T19 T20 T21 | Use a separate test driver for host service policy. Show the same SDK checkpoints with host checks disabled, passing, stale and failing. Capture service decisions outside the SDK ledger | A47 A52 A53 A54 A55 A61 A64 |
| T23 | T22 | Verify staged recovery and retirement across a published change. Revoke a rollback dependency, simulate cached clients, fail the DNS writer and prove the reverse consumer set remains protected | A32 A56 |

**Exit.** Repeat the routed path with unchanged Shop 1 and Shop 3 definitions. Prove each required configuration relationship and the independent host service policy, including failure of a T3 pair. Include the active/active rehearsal from T25 before claiming the complete third review gate.

## Pilots 4 and 5. Concurrency, distribution and engines

| Task | Needs | Deliver and test first | Primary cases |
|---|---|---|---|
| T24 | T23 | Add versioned routing, redelivery, scalable indexes and bounded recomputation. Replace broker and worker, expire leases and replay a deterministic schedule. An unapproved target substitution yields zero permits | A28 A29 C11 C12 |
| T25 | T23 | In the **host harness** exercise the shared capacity ledger, active/active evacuation, concurrent drains and failed T3 path under [continuity rules](../continuity.md). Contrast with the same SDK conflict checks alone | A30 A31 A36 A37 |
| T26 | T24 T25 | Qualify native and AS3 overlap detection. Include generated objects, tenant ownership, stale lock key, mixed outcomes, hidden save and membership effects. Exercise other engines separately when supported | A40 |
| T27 | T15 T26 | Repeat independent provider authoring and recovery in every [binding](../bindings.md#per-language-delivery). Run against installed packages. Keep a separate result for every language and protected host-backed surface | A42 |
| T28 | T27 | Complete the [stock batches](extensions.md#delivery-batches) one operation and source version at a time. Publish limitations, user examples, support matrix, negative fixtures and the reproducible evidence bundle | All applicable regressions |

T24 and T25 can proceed independently after T23. Record gate 3 after its cross-site and evacuation evidence. Record gate 4 only after both concurrency tasks pass the scale experiment. Gate 5 requires the engine evidence. Gate completion and binding or provider availability are separate claims.

## How to verify a patch

Start in a checkout with the repository's pinned companion crates and toolchain. Inspect [workspace paths](../../../../Cargo.toml), current CI and applicable repository instructions. Run the affected tests first. Commands below name existing packages and the **future** test targets from this plan. The new targets must compile and execute actual tests before recording a pass.

```sh
cargo test --locked -p bigip-estate --test estate_contract
cargo test --locked -p bigip-orchestrator --test estate_driver
cargo test --locked -p bigip-control --test estate_pilot
cargo test --locked -p bigip-execution --test allocation --test config_sync --test lost_commit --test late_commit
cargo test --locked -p bigip-estate -p bigip-orchestrator -p bigip-application -p bigip-execution -p bigip-control
cargo fmt --all --check
python3 tools/check-layers.py
python3 tools/check-errors.py
python3 tools/check-links.py
cargo clippy --locked --workspace --all-features --all-targets -- -D warnings
cargo test --locked --workspace --all-features
```

For bindings run the applicable package builds and installed tests from the target's CI as well. Test the minimal feature set with stock clients disabled. An unavailable toolchain, missing sibling checkout, unsupported carrier, lack of lab evidence or skipped language is a named gap. Separate an environmental failure from an assertion failure. Record exact package versions, test counts and filters. A command that selected zero tests is incomplete.

## Completion record

```text
task / subcase / target commit / prerequisite evidence
contract and invariant IDs / fixture digest / source, pack and binding revisions
first failing test and reason / exact commands / selected, passed, failed, skipped
expected and observed: graph, attempted writes, retained state, CARS report
injected failure point / record before crash / recovery outcome / duplicates
public API, docs and callers changed / generated files regenerated
qualification: fixture, installed package, integration or live lab
unresolved gaps / next eligible task / reviewer evidence
```

Reviewers should be able to remove one guard and see the expected test fail. Keep the original assertion and any failed run alongside the correction. Never use a later successful rerun to hide an invariant violation.
