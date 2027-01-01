# Conformance tests and expected results

[Plan](../implementation.md) · [Task IDs](tasks.md) · [Fixture data](cases.json) · [Full review scenarios](../review.md#acceptance-scenarios) · [CARS](../cars.md)

The JSON is test input and expected output for a future runner. It contains no executable instructions, credentials or live observations. Build tests against public APIs. Keep expected results independent of the planner under test. Identical counts are necessary but insufficient. Assert the exact identities, edges, revisions, roles, effect attempts and protected state.

## Test harness

Use a virtual clock, an exclusive fake authority, an injectable transactional store, a deterministic provider registry and an executor that records a call **before** returning or failing. Choose a fixed time in the validity windows. A crash discards all process memory and leaves the last durable state and fake remote state intact. Control remote commit and reply delivery independently.

1. Parse `schema = estate-design-vectors/1` and `synthetic = true`. Reject missing or additional fields, duplicate IDs, wrong types, unknown labels and invalid lengths. Each test starts from a fresh fixture unless its fault explicitly requests reopen.
2. Build inputs using all pinned records from [the example directory](../examples/README.md). Provide synthetic approvals, authority evidence and qualified fake endpoints explicitly. Supply fresh claims for the selected assignment. The supplied placement examples are only for revision 9. Include a negative test that tries to reuse them for revision 7.
3. Record every provider read and effect, every per-object write and every logical deployment submission separately. Include the action, target, key, revision, owner, operation, attempt, dispatch epoch, result and checkpoint. A forbidden attempt fails the case even if the fake rejects it. A trace with a hidden inverse fails.
4. Execute the direct driver. Replay through a fresh manually advanced driver against the same seed. Compare effective intent, target sets, ordered logical effects, resulting bindings, protected state and configuration report. Normalise only correlation values whose equality is irrelevant across independent runs. Within a run require exact correlation.
5. For each nonterminal prefix reopen the store. Redeliver the previous event once and try the previous checkpoint version. Assert prior effects are neither duplicated nor forgotten. Repeat with action completion order shuffled where the graph allows concurrency. Check partial-order edges in concurrent histories.
6. Implement a negative control for the harness itself. Inject an extra Shop pool write after WAF failure, a duplicate allocation and a fabricated peer success. Each must be detected even when the candidate and reported status look correct.

## Shape oracle

The `shapes` array lists twelve independent selections. Count `edge` public virtual destinations, `t2` internal public-handoff destinations, `private` application-only destinations, `vips` managed address slots and `views` physical device views. Count a synchronised common object once and required peer evidence per member. `publicSites` is the approved publication scope. A generated helper object is not an extra listener.

| Estate | Physical views per workload | Address and transport check |
|---|---:|---|
| Pair | 2 | Web and private services can share the configuration authority. External public A. No GTM work |
| GTM | 5 | East web pair, separate private pair and one DNS member. No T1-to-T2 handoff |
| Global | 14 | Two ingress pairs, four deployed web members, two private pairs and two DNS members. Check the actual inventory when counting |
| Four-tier | 24 | Two ingress pairs, six candidate web members, two private pairs, two DNS members and eight externally owned T3 members |

The [three-estate views](../examples/device-views.md) and [routed table](../examples/four-tier.md#physical-device-results) supply exact native roles. Across all selections inspect 135 device views. For each row compare member address, writer or receiver, local operations, common projection digest, chosen service ports and zero writes for excluded targets. Derive named obligations first. Removing one obligation while preserving the number of views must fail.

## Pair trace oracle

Use the [Shop 1 pair](driver.md#one-pair-from-an-empty-start). See the [P10 diagnostic](../cars.md#example-of-a-failed-consistency-check) for one exact failure report. This fixture isolates deployment from acquisition. IDs, certificate handles and the exclusive address are **already durably bound** to Shop. The onboarding verification succeeds. A full authorised inventory is supplied unless replaced by a fault. Credentials, time, owner rights, approvals and provider capabilities are valid by construction.

| Field | Meaning |
|---|---|
| `base` | `empty` has no Shop objects, shared installations or DNS. `installed` has both owner projections with valid evidence. `current` adds exact Shop and DNS state, edge records and proofs |
| `inject` | One named perturbation. All other results are successful. `none` is the positive control |
| `attempts` | Exact ordered calls to the fake deployment-unit executor, including refused calls. `http` and `waf` are separate owner submissions. `shop` deploys the complete pair unit and `dns` ensures the external record. Compare nested native attempts separately |
| `result` | Expected [driver report](driver.md#return-contract). `Preview` is the separate read-only preview operation |
| `stop` | First affected logical component or `job` for settlement. Null means no blocker |

Use the reference serial order. Each fake changed deployment consumes one logical submission with its own correlation, then returns sub-operation observations. The real pack can have several native operations per unit. Count their individual permits and never allow a forbidden sub-operation. Reused projections produce no submission. Publication of a release in the owner catalogue is recorded separately from service DNS. Fake recovery retains known changes when no inverse grant is supplied.

### Fault definitions

| Cases | Exact fixture change and extra assertions |
|---|---|
| P01–P03 | Empty, installed, then fully current. Require two active shared edges at completion. No allocation, certificate order or unnecessary reinstallation |
| P04–P05 | The specified owner returns a correlated refusal with no earlier uncertain attempt. Zero Shop objects, including disabled ones. P05 retains the verified HTTP installation |
| P06–P08 | WAF task accepted, reply lost, then lost after remote commit followed by a fresh process inspecting that original attempt. First two return at the first event wait. Last case verifies all owner facets and completes with exactly one WAF attempt |
| P09–P10 | Peer read is temporarily unavailable with a permitted later refresh, then positively confirms the wrong enforcement mode. No WAF publication or Shop write. Preserve partial owner effects |
| P11–P13 | Remove the WAF owner assignment or select preinstalled or external with no proof. Preflight cannot supply it. Zero owner attempts. Use separate synthetic policy pins for changed modes |
| P14 | WAF approval is deferred when its exact stage is requested after HTTP. Owner rights are present. Return the approval digest. No WAF send |
| P15–P16 | Shop refusal occurs before native mutation, or the peer read is temporarily missing after the write. In both cases keep owner releases. Keep uncertain consumer uses protected. No DNS |
| P17–P19 | DNS refuses, remains uncertain, or commits and loses its reply before a successful inspection after restart. Preserve the verified Shop pair and active uses. No second update |
| P20–P22 | Deliver the WAF success twice, deliver incompatible terminal results in the same event batch, then lose the promotion reply. Only identical replay succeeds immediately. Quarantine contradictions. Inspect the publication by original identity |
| P23–P24 | Foreign WAF under the expected key, then an eager release that has no available operation or proof. No adoption, no consumer-initiated owner write |
| P25 | Replace a device after both releases complete but before Shop. The prior generation is invalid. The fixture provides no replacement qualification. Do not send to either generation |
| P26 | Final configuration evidence becomes stale after DNS. A refresh is possible after the call deadline. Keep the report incomplete and all effects retained |
| P27 | A newer desired head wins the last conditional transaction. All old attempts are already settled at a safe boundary. Return the superseded run and preserve observed state. No publication of old success as current |
| P28 | The installed WAF changes to an unauthorised revision at the pre-Shop check. The previously successful receipt is historical. Withhold the workload and require a new decision |
| P29 | The owner inventory lacks a page, with no permitted reader to fill it now. Absence is unproved. Request the missing input before any mutation |
| P30 | Request preview only. Read complete inputs and return the conditional stages, with zero externally mutating calls |

Repeat P05 against AWS Shop with no private installation yet. The required shared set covers both public and private configuration. Assert **zero private virtual, private DNS, public virtual, T1 and public DNS writes**. Repeat with a second unrelated workload that has no dependency on this WAF. Its eligibility is unchanged. For a second consumer of this same projection use [A51](../review.md#acceptance-scenarios).

## Group oracle

The `joins` array exercises [four-tier assignment 9](../examples/four-tier.yaml) at the ingress decision. Other required inputs and shared owner installations have succeeded. Each bit string uses `1` for true and `0` for false, left to right. These are snapshots of decision inputs, not commands to be run sequentially.

| Field | Meaning |
|---|---|
| `group` | `common` joins both sites, `split` joins each site locally, `missing` lacks a mandatory West relation |
| `t2` | Successful deployments for East 1, East 2, West 1, West 2. A zero is still pending. Repeat with a failed deployment to test the same exclusion and a different reason |
| `sockets` | East and West have complete approved material for their own pools. Even a known value needs its producer's success |
| `t1` | East and West ingress deployments already succeeded. Do not offer either twice |
| `hostTests` | Additional controller-only pre-ingress service verdict for East and West. A common group requires both. Exclude these bits entirely from SDK inputs |
| `offer` | Exact set of newly eligible ingress sites from the SDK, in canonical order, using `E` and `W` |
| `hostDispatchable` | Subset the controller may submit under the extra tests |
| `dns` | SDK publication eligibility for the approved two-site answer set, independent of host VIP tests |

In G06 the supplied success bits are historical observations. They cannot establish a current deployment group without a resolved relationship. In G07 the common deployment set has succeeded. West is still missing a material socket for its own pool. In G09 and G14 publication is eligible, with the host free to check VIPs first. Test a host hold without modifying the SDK result. Change the West 2 output to an East IP, duplicate a socket, omit a port, change a generation and send a stale producer result as separate tests. Require the exact offending keys.

## CARS acceptance

These checks exercise competing priorities. A preference change that reverses any expected choice is a regression. The setup uses the pair or routed fixture, with bounded time and complete grants unless explicitly changed.

| ID | Inject | Expected assertion |
|---|---|---|
| C01 | Same wrong effective setting on both peers | Both fail against intent even though the peer diff is empty. No success report |
| C02 | Active in blocking mode and standby in transparent mode, then hide the standby observation | `Mismatch` followed by `Unknown`. Neither qualifies. No reduction of required target count |
| C03 | Distinct approved origin pools and member-local addresses | Functional comparison passes despite different native bytes. An undeclared exception fails |
| C04 | All deployments pass individually but T1 contains the wrong site's endpoint | Cross-target comparison fails. No new publication or job success |
| C05 | Offer a fast write with no proof of the active policy and a slower fully qualified write | Only the latter is admissible. If both lack proof return a gap |
| C06 | Accept new desired state before the old write, then while the old write is uncertain | Zero unsent old work starts. Settle the attempt. Build the newest candidate from actual observations |
| C07 | Revision 14 needs an unsupported field, revision 12 is still serving | Report 14 blocked and 12 active. No silent downgrade, partial success or invented equivalent |
| C08 | A tracked release advances while an identical-looking pinned reference remains at 12 | Respect each binding. Refresh only authorised tracking. Treat revision IDs as opaque |
| C09 | A new head races the final success commit | Exactly one conditional winner. If success won first retain its historical version. Otherwise no current success for the old job |
| C10 | Recovery-capable slower route competes with an equally accurate route that loses recovery state on worker loss | Select the recoverable route. If inspection is mandatory, an incapable route is ineligible |
| C11 | Shuffle all input pages and completion order. Vary batch size and parallelism | Same desired digest, eligible sets at equal checkpoints, material results, protected state and comparison report, excluding declared nondeterministic evidence fields |
| C12 | Add unrelated sites, then an actual global dependency | Hold the original selection fixed. Unrelated scopes cause no new device writes or invalidation. The real dependency explains its additional work |

Record the original failed invariant even if a later retry recovers. Use the [scale experiment](../review.md#measuring-the-scale-gate) to measure efficiency only after the consistency, accuracy and resilience assertions pass.
