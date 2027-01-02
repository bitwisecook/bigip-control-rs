# Control Offsite review and acceptance scenarios

[Design index](README.md) · [Provider API](provider-api.md) · [Shop examples](shop.md)

Apply [CARS](cars.md) to the SDK and the controller. Use the [ordered task list](implementation/tasks.md) to assign A01–A65. Run the [additional consistency and driver cases](implementation/conformance.md) alongside them. A local deployment uses the same checks with embedded delivery and needs no external controller.

This is a proposed integration boundary for review with Control Offsite. It builds on the public [host API](../reconciliation.md), [execution protocol](../execution-contracts.md) and the existing shared-group handoff. It makes no claim that a particular private service already exports these methods.

## Ownership during one change

**Successful deployment makes the next dependent operation eligible.** Service rollout is a second decision made by the caller. The SDK can hand back an eligible T1 after four successful T2 deployments. Control Offsite may still be waiting on one of eight service probes. Show both results and retain their independent histories.

| Concern | BIG-IP Control and its standard library | Host, including Control Offsite |
|---|---|---|
| Authoring | Typed definitions, source maps, composition, diagnostics and projection rules | Editors, user permissions, publication, version history and artefact custody |
| Provider selection | Contracts, stock implementations, validation and explicit question batches | Configure instances, route workers, delegate scope or supply equivalent snapshots |
| Dynamic changes | Compare supplied answers, identify affected dependencies, plan a bounded update | Watch or poll, debounce, recover feed gaps, select refresh intervals and initiate a request |
| IDs and IPAM | Typed requests, proposals, evidence requirements and transition rules | Choose issuers, operate the durable service or embedded store and retain cross-source bindings |
| Shared resources | Resolve, install or reuse the owner projection, verify the exact pin and block workload writes on a missing prerequisite | Supply owner rights and optional cross-job policy, scheduling and retirement decisions |
| Onboarding | Resolve the portable baseline against an estate and qualify the resulting units | Admit physical targets, supply bootstrap evidence, schedule maintenance and invoke recovery |
| Device operations | Check native scope, record the terminal deployment result and expose eligible successors with bound outputs | Decide whether and when to submit each successor |
| Service rollout | Supply the exact configuration graph, target generations and deployment receipts | Decide probe requirements, traffic readiness, cross-controller capacity, sign-off and rollback |
| Approval | Enforce authority and the exact operation scope | Choose human or automated policy and own its decisions and audit trail |
| Continuing operations | Return expiry, pending inspections, affected scope and safe next actions | Schedule certificate renewal, lease renewal, membership refresh, drift checks and resumption |

The proposed SDK can provide the local reducer and journal. The customer can use that path, supply equivalent services, or consume a plan with an external executor. Choose one durable owner of each conflict domain. Never run two writers against overlapping claims with independent histories.

### What the daemon needs from a bounded invocation

```text
SubjectRequest = Bind(assignmentRef, desiredRevision)
               | Maintain(acceptedBinding, expectedGeneration, maintenanceRequest)
               | Resume(runRef, expectedCheckpoint, events)
HostRequest = (requestId, mode, principalRef, subject: SubjectRequest,
               expectedDeploymentVersion, suppliedSnapshotRefs, priorBindingRefs,
               acceptedOutputRefs, approvals?, suppliedTime, budget)
HostResult = (status, observedDeploymentVersion, candidateRefs, nextQuestions,
              dependencyRequests, acceptedFacts, dependencyIndexDelta,
              verifiedBindingChanges, outstandingAttempts, protectedResources,
              evidenceExpiries, maintenanceConditions, nextAction?, wake,
              redactedDiagnostics, traceRef)
Dependency = (authority, bindingRevision, selectedScope, selectorType,
              predicateDomain, consumedFields, affectedSubjects, inputRevision,
              expiry?, requiredConsistency)
```

A maintenance request can begin at a hand-managed binding without creating a workload. Resume names the committed checkpoint, including the original request and authority. Each invocation has exactly one subject. An accepted result can be paged and persisted. Disclosing a dependency is subject to the same scope as the source. Keep a safe rescan scope when a predicate is opaque. A name selector for AWS must match an instance that did not exist in the previous answer. An index of old instance IDs alone is insufficient.

The [agent handover](maintenance.md) defines `advance`, wake conditions, agent-initiated repairs and the minimum evidence an agent receives even after settlement. An external host can use this contract with no standing SDK process.

### Event sequence to review

1. The host accepts a deployment and persists its dependency set with the applied revision. It owns subscriptions and polling. It can index predicates locally or supply bounded changes to `inventory.affected`.
2. An event identifies a potential change. The host refreshes the relevant authorised slice or supplies an authoritative complete update. Duplicate, stale and out-of-order notifications are handled by source revision rules. Arrival order is insufficient. A gap requires an appropriate rescan.
3. The host calls the library with the new input and accepted prior version. Compare consumed material separately from irrelevant source metadata. An unchanged effective set can refresh observations without a new device operation.
4. For a material change, produce an exact candidate. Re-evaluate validity and exposure before permitting changes. A newer event during approval can invalidate the candidate. A newer event during execution produces a successor at a safe boundary after any uncertainty is inspected.
5. The host persists accepted proof and dependency changes, advances its own cursor under its delivery policy and arranges any required return. Failure between commits must leave an idempotent retry or a bounded rescan obligation.
6. Stop the daemon. The last accepted device state and durable records remain. The library acts only on a future call. Expired evidence blocks new use. No unattended lease safety may rely on the library waking up.

## Small, hybrid and enterprise installations

| Dimension | One pair | Several sites and cloud | Distributed enterprise |
|---|---|---|---|
| Inputs | Files or direct values, existing device and fixed VIP | NetBox, cloud APIs, service directory and separate DNS views | Partitioned inventory, scoped joins, independent team catalogues |
| Identity | Immutable customer key and local durable bindings | Registry and external aliases | Delegated issuers, reverse index, migration and controlled projection |
| Execution | One process and durable local authority | Site-local clients and shared claim service | Routed workers, authority epochs, shared store, retention and recovery service |
| Updates | Person or scheduled script | Customer daemon and bounded refresh | Partitioned host feeds, cursor recovery, dependency index and fair queues |
| Review | One concrete preview | Per-site prerequisites, reservations and publication | Independent approvals by scope, stage and effect, with retained checkpoints |

Scale by querying only the relevant inventory slice and graph closure. Bound provider calls, pages, selector fan-out, candidate search and outstanding effects separately. Keep quotas by tenant and source. Share immutable observations only across equivalent authorisation views. Keep bulk host scheduling out of the portable API.

For example, 300 applications consuming one public certificate require one authorised certificate read per equivalent snapshot and visibility scope, plus a dependency edge for every consuming projection. A new certificate pin can affect hundreds of placements. The host can evaluate those in waves. A failure at one placement retains the old version for that consumer.

## Decisions for the review

| Decision to test | Proposed default | Evidence that would change the design |
|---|---|---|
| Where do stable intake and child IDs originate? | Accept an external issuer or host-supplied IDs, retain source incarnations and alias history | A source cannot distinguish name reuse or supply an intake key. It needs a durable intake mapping |
| Where do bindings live? | Use one host-owned or embedded durable store with conditional transitions and reverse indexes | A host splits claims, operation permits and binding history without a recoverable handoff |
| How can an allocator prove uniqueness? | Qualify by actual conflict domain and guarantee. Use a gateway when required | Writers can bypass the gateway, or inspection cannot attribute a possible mutation |
| How does a host approve late values? | Separate preparation and concrete child approvals. An automated policy may issue the latter | Current approval records cannot bind a child candidate to the parent receipt and scope |
| Which source owns endpoint removal? | Complete current view plus a declared stabilisation and drain policy | A provider supplies only deltas without an authoritative rescan |
| How do we prove a shared release? | Exact owner, pin, target, type, projection digest, epoch and required facets | Existing evidence only proves a name or catalogue entry |
| Who admits T2 selection? | Conditional slot claims, sealed population, site join and exact dependent preview | The scheduler can deliver work to arbitrary agents but cannot attest assignment or membership |
| Which device changes are initially possible? | BIG-IP only, qualified per operation and build | A required proof or inverse is unavailable. The associated capability remains blocked |
| Which provider functions merit stock support? | Common independently useful interfaces first. Keep bespoke orchestration in recipes | A common customer requirement cannot be expressed without changing the planner or bypassing a guarantee |

## Response to the first review

The [critique](critique.md) evaluates the first draft. This table distinguishes current design decisions from evidence still needed. The SDK and reference host can change their interfaces together before production.

| Review finding | Design decision | Decisive trial |
|---|---|---|
| Application details leak into platform configuration | Use [one assignment](definitions.md#assignment-resolution) for each baseline, installed export or application. Policies refer to exposure classes. Assignments bring scoped mandates | A43. Add a different owner, hostname, backend source and listener key without changing a platform or shared definition |
| A rebuild repins the estate | Resolve roles and writer rules against [separate inventory and claims](examples/placements.yaml). Use an exact estate pin in the published assignment. A host may select the pin by channel before publication. No compatibility range is needed | A44. Rebuild the proposed writer. Require a new physical identity and proofs, preserve every assignment |
| Application authors must learn the allocator and issuer protocols | Declare a purpose, family and disposition. Derive and display reachable operations. Use [four provider shapes](provider-api.md#four-shapes-for-an-author), a small reading and registry-owned evidence | A12, A14 and A45. Substitute a reader with partial visibility and an allocator with immediate durable commitment |
| The host and SDK could grow separate allocation protocols | Use one owner-scoped `Hold` for IDs and scarce values, one journal, admission receipts and inspection. The host can replace its current protocol directly | A05, A06, A39 and A42. Inspect the same possibly successful operation after restart before trying to change it |
| T2 self IPs are fixed after placement | Seal selection and render T1 and T2 in one candidate. A matching deployment receipt satisfies the [deployment dependency](planning.md#a-fixed-address-evidence-gate). A new address or different target changes material input | A09, A27 and A47. Separate a failed service test, late deployment receipt and changed socket |
| An agent needs a permitted repair and a wake condition | Return [conditions, requests, bounds and a single-step decision](maintenance.md). Queue and verify by delivery unit. Account for other controllers before allowing a reduction | A30, A37, A47 and A50. A floor of one permits a bounded response to failure. A floor of two can require a replacement first |
| A real site needs path, identity and lifecycle choices | Record balancing, persistence, TTL, client-address need, health grants, self-IP policy, explicit SNAT sources, shared address lifetime and [database scope](examples/authoring.md#one-replicated-postgresql-database) | A10, A16, A35, A48 and A49. Test wrong listeners, filtered callers, host ownership, reversed paths and writers |
| First integrations and cost of language coverage | Test DNS, EndpointSlices, ELBv2 target groups and Consul first. Use existing reader behaviour as a qualification corpus where available. Repeat one reader independently in Python. See [the language decision](bindings.md) | A12, A14 and A42. Disable the stock client and prove full customer implementation, restart and inspection in each binding |
| Schema freeze before the first real plan | Exercise a literal site on an HA pair and a routed deployment, including recovery. Treat draft fingerprints as trial-local | A01, A02 and A46. Validate the portable graph even when the BIG-IP pack is unavailable |

## Acceptance scenarios

Score these scenarios against the responsible layer. Service probes, continuity, drain, host approvals and dispatch holds are **controller tests**. A hold in those tests means the controller withholds the next call. SDK tests check deployment success, dependency order, material values, safe execution and recovery. Run both paths against the same deployment receipts.

Use these IDs as stable case names within the trial corpus. Each defines input changes and an expected result. The first implementation milestone should turn them into test functions, with separate variants for each named fault, binding and applicable backend. Begin with a strict trial schema for the four definition bodies, assignments, snapshots, claims, operation values and proof references. Reject unknown or duplicate keys, invalid references, type mismatches and invalid ownership before any provider effect. A valid file is only the first gate. The scenarios below remain design requirements. They have not been run against live providers or devices.

| ID | Exercise | Required result |
|---|---|---|
| A01 | Bind three unchanged Shop revisions to all four estates | Match the [first nine combinations](shop.md#the-nine-expected-combinations) and [three routed cases](examples/four-tier.md#what-changes-by-workload), identities, scope and visibility |
| A02 | Bind onboarding 7 to an HA pair and a standalone L7 target | Distinct attachments and group operations. Missing physical identity blocks even a matching IP |
| A03 | Drop the WAF release on one T2 | No workload configuration writes before every required shared projection is usable. Only an authorised owner can install the missing policy |
| A04 | Compose a complete profile and a profile from fragments | Preserve borrowed data. Reject a disallowed cipher or unauthorised override with source paths |
| A05 | Give two processes the last IP and lose the winner's reply | One exclusion, one winning allocation, inspection before further effects |
| A06 | Restart and replan with zero capacity remaining | Lookup the committed allocation. Zero reserve calls |
| A07 | Lose a binding, delete a provider record or change the issuer | Hold and explain recovery. No silent replacement |
| A08 | Rename a service, reuse an old display name and fail over the writer | Preserve original IDs across rename and failover. New incarnation receives distinct rights |
| A09 | Return a wrong-site, duplicate, stale and late T2 result | Count only accepted distinct current producers. No partial East activation |
| A10 | Roll a certificate and return the wrong leaf on one member | Keep prior version and block the affected exposure. No automatic reissuance |
| A11 | Rotate one East EC2 instance and replay the event | Only affected East pools change once. Unrelated DNS and addresses remain untouched |
| A12 | Return an ACL-filtered Consul list or expired Kubernetes cursor | No destructive diff. Host receives a refresh requirement |
| A13 | Stop the invoking process with no outstanding admitted work | No further membership query, renewal, poll, device call or provider write |
| A14 | Replace the provider with a customer implementation from another language | Same typed answer, scope limits, recovery semantics and effective projection. Record implementation change |
| A15 | Attempt retirement during a pending attach or retained rollback | Block until the last uncertain and retained edge clears under exclusion |
| A16 | Request a private VIP from a public-only network | Reject placement. No public DNS, unrestricted listener or unverified alternate path |
| A17 | Return the same wrong route under a newer source revision | Reject the path regardless of freshness |
| A18 | Exercise a new read-only customer operation in all four definition kinds | Same type and provenance model. No implicit ability to write |
| A19 | Resolve `platform/http@4` against a mixed fleet with different shipped parent defaults | Show the per-field inheritance chain and impacted consumers per build. Reject an unqualified attachment on the affected device |
| A20 | Name a customer policy like a factory object and put it in `/Common` | Preserve observed identity, ownership and unknown origin until independent evidence resolves it |
| A21 | Interrupt a [captured inventory](inventory.md) after staging, then let an expired producer and its replacement both try to publish | No staged rows are visible. Only the valid generation can become readable. Old pages stay pinned or report expiry |
| A22 | Present a complete capture containing a VIP, a different saved value and no current read | Explain the difference, require current evidence for a write. A complete capture cannot authorise live adoption |
| A23 | Ask for a second device using an otherwise valid page cursor or archive grant | Deny before exposing counts, keys, content or presence. Ordinary browsing requires no raw archive transfer |
| A24 | Two grants see different subsets of the same upstream page | No cache sharing across visibility boundaries. Partial coverage cannot remove objects missing from the filtered result |
| A25 | Capture factory evidence on two customised members of the same build, then repeat across an upgrade during collection | Separate explicit and inherited values even when equal. Reject mixed-build evidence and exclude local settings from reusable facts |
| A26 | Compare two disagreeing default sources and a denied module read | Keep conflicts and gaps scoped to the affected entries. Unrelated qualified fields remain available |
| A27 | Feed the same invalid T2 cohort through a stock selector, a custom rule and a pull scheduler | Reject repeated hypervisors, wrong sites and missing WAF capability evidence identically. Zero permits |
| A28 | Reroute an admitted work reference after broker replacement, then change its requested target | Preserve the first operation through redelivery. Reject a changed target without a successor placement |
| A29 | Refresh a health timestamp, change a chart label, then add a writer inside a selected group | Recheck the predicate, update the display, then invalidate the material approval respectively |
| A30 | Race a membership change, certificate update and maintenance drain on different keys | Under the [three-path example](continuity.md#worked-race-across-controllers), only one disruptive transition wins. A provably unrelated site still progresses |
| A31 | Lose a worker after submission and allow its lease to expire | Preserve the possibly lost path in continuity accounting. Prohibit a second loss until inspection and conditional settlement |
| A32 | Attempt rollback to a revoked certificate, a reassigned IP or a withdrawn policy | Reject the old inverse. Retain the dependencies while choosing a viable forward recovery or withdrawal |
| A33 | Renew the same shared definition across two sites with one consumer following and one pinned | Materialise exact projection revisions. A tracking policy can allow only its bounded change. Preserve old edges. No silent in-place update under a pinned user |
| A34 | Return a partial block list and partial consumer index during retirement | Enforce the owner's stale-use deadline and refuse destructive refresh or last-user inference |
| A35 | Use [Shop on the routed estate](examples/four-tier.md) with broken reverse adjacency despite a green monitor | Block activation. Require qualified T3 source and return evidence. Zero T3 mutations in forward and recovery paths |
| A36 | Drain a T2 and lose its preferred T3 pair | Verify overlap, new-connection priority, remaining headroom, recorded old flows and the fallback source. Stop further impairment during unresolved failure |
| A37 | Evacuate an active/active member serving several traffic groups | Count all groups and recipient capacity. Block when one group remains, reacquires ownership or is invisible to the safety authority |
| A38 | Change visibility mid-subscription and open a previously valid cross-view link | Revoke snapshot and replay position. Obtain a fresh grant before returning any row, edge or aggregate |
| A39 | Switch provider versions while a reservation is unresolved | Settle the operation against its original authority before removing the inspection route. Keep exclusion if unresolved |
| A40 | Replace an AS3 tenant and request concurrent native writes inside and outside its scope | Reject generated-object overlap. Permit the disjoint case only when full footprints, shared claims and continuity are independent |
| A41 | Drop the process at every [admission boundary](admission.md#admission-and-crash-boundaries) under direct dispatch and queued delivery | Same material plan and final accounting. No additional device request after possible acceptance without proof |
| A42 | Disable stock integrations. In each binding write a reader, allocator, conditional writer and rule from scratch. Reopen the preparation transcript from another language | Zero stock calls. Preserve operation identity and evidence. Exactly one admitted external allocation, independent provider logic and the same effective endpoints |
| A43 | Add Help to the [Store pair](examples/authoring.md) | Same estate, shared security, onboarding and Store digests. One new Help assignment, separate address and projection edge |
| A44 | Rebuild a member, then change only the eligible writer | No change to assignment or estate. Replace the affected physical proof, fence the prior writer and re-evaluate its delivery unit |
| A45 | Bind unchanged Shop to a scoped allocator with permanent create and no commit method | One admitted ensure and independently proved durable ownership. No fabricated commit or duplicate reserve. Refuse an unqualified writer |
| A46 | Remove the BIG-IP pack from the registry | Portable validation, resolution, claims analysis and placement proposals remain intelligible. Block platform qualification, rendering and device writes with the missing capability |
| A47 | Lose a readiness probe after all T2 deployments succeed, then prove a failure after service is live | SDK reports T1 eligible. Host withholds T1 on the initial probe failure and applies its own incident and recovery policy on later loss |
| A48 | Add a floating self IP, occupy a private candidate on another authority and let a management service answer the handoff probe | Retain only the explicit permitted SNAT sources. Exclude the occupied address. Reject the wrong service even with a successful TCP handshake |
| A49 | Switch to a single fenced writer or require a source-dependent WAF on a translated path | Hold on missing cross-site routing or client identity. No promotion of a replica, wider OTLP source or public fallback |
| A50 | Queue a pool update while an unrelated policy change awaits ConfigSync. Replay a bounded decision after losing the worker | Inspect the entire group delta, withhold an unsafe sync, preserve the pending claim and return at most one correlated next action |
| A51 | Deploy two applications concurrently to a pair missing a common installed policy. Fail one after installation | One owner installation, two independent attachment decisions. The surviving consumer retains its policy. Repeat in preinstalled mode and observe no creation |
| A52 | Replay the [seven of eight checks](shop.md#one-missing-proof) after four successful T2 deployments | SDK offers T1. The controller issues zero T1 or DNS writes. Repeat with an incomplete T2 deployment and require the SDK itself to withhold T1 |
| A53 | Expire a service probe after dispatch, then replace a device incarnation | The controller renews its observation without changing the deployment receipt. The changed device needs an SDK successor decision |
| A54 | Sync a pair, return the wrong site on a VIP probe and repeat with a failed asset route or redirect | SDK offers publication. The controller withholds external A or GTM writes. Test the correct hostname at the VIP. Publish and verify the exact set only after every required path passes |
| A55 | Prepare an ACME TXT challenge. Fail the private Redis VIP check while the other private listeners work | The controller withholds the cache record and dependent public deployment. The validation grant permits only its scoped challenge. Passing private services cannot appear in public DNS |
| A56 | Withdraw a published VIP with cached clients, an uncertain DNS writer and a retained shared dependency | Inspect the writer, protect cached and direct callers, drain outside in. No premature inner removal or shared retirement |
| A57 | Rename tier labels, reorder inventory pages and resolve the same relationships through a customer reader | Equivalent dependencies, membership and proof obligations, with source attribution. No order inferred from names, enumeration or numeric tiers |
| A58 | Supply the [shared, independent and incomplete group answers](examples/README.md#same-estate-different-lookup) | All four deployments succeed. For known groups the SDK offers both T1 steps. Only the independent grouping lets the host release East while West fails its probe. An unknown mandatory deployment group prevents SDK selection |
| A59 | Change a lookup after approval, keeping the same endpoint IP but changing its ingress adjacency, group or issuer | Invalidate affected permits and require a successor decision. Retain the prior graph for recovery and explain the changed source |
| A60 | Have a custom rule omit a required edge, create a deployment cycle or request an unauthorised lookup | Reject the proposal with field paths and reasons. A hidden dependency cannot be removed by a rule or fulfilled by a direct fallback |
| A61 | Resolve [direct and layered paths](library.md#selecting-the-path-and-its-checks-by-lookup) and omit the host probe profile | Only the layered path has an SDK handoff dependency. Missing test profiles hold the managed rollout without changing deployment outcomes |
| A62 | Execute the same complete graph with a direct driver and a controlled driver, with no probe provider in the first | Both receive the same eligible successors. Direct deployment completes without a service test. The controller can pause before any newly eligible write |
| A63 | Receive an accepted task, an uncertain response, then the correlated terminal success twice | No early successor. Record one completion and one logical successor. A failed or partial unit never satisfies the join |
| A64 | Restart the host after T2 success while a service probe fails. Repair the service outside the SDK and repeat the probe | Recover the host hold, then submit T1 once with no T2 reapplication. A material change requires a new candidate |
| A65 | Return a successful deployment with a required late-bound endpoint missing | Retain deployment success. Resolve the missing value before rendering the consumer. A service probe cannot manufacture a configuration input |

## Implementation gates

Set the invariants of [input and admission](admission.md), [continuity](continuity.md), [shared release](shared-releases.md), [inventory](inventory.md) and [host delivery](../execution-contracts.md) before the pilots. Exercise both the pair and routed paths before freezing their first wire schemas. Broaden the standard library only after those contracts are stable. Change trial schemas and all callers together. Require one exact trial fingerprint across bindings and reject stale trial data before admitting work. For each gate record both SDK and host revisions, input and pack versions, test scope, grants, injected faults, expected and actual effects, counters, observations, recovery result and unresolved gaps. All five gates still need implementation evidence.

| Gate | Trial | Evidence to advance |
|---|---|---|
| 1 · Investigate a hand-managed pair | Use an external path or metadata reader. Rename a device, then rebuild it. Restrict visibility and reconnect the live view | Attributed and ambiguous matches remain legible without adoption. Every lookup, link, count and replay is scoped. No mutating calls, including allocation |
| 2 · Deploy one native application | Use Shop 1, a local range, an independently released dependency and an existing HA pair. Compare the rendered result and ownership with a hand-authored native example. Race the final IP, lose the reply, restart the host and fail over the writer | One conditional reservation, exact child approval, proved attachment and observed peer state. Recovery survives a new process and the [cross-language pilot](bindings.md#first-qualification-milestone) |
| 3 · Reuse the workload across four tiers | Bind the identical Shop 1 pin to the routed estate. Repeat with Shop 3. Rotate a managed dependency, evacuate T2, fail a T3 pair and rehearse active/active maintenance | Reviewed topology differences, independent serving and return proofs, correct priority fallback, all traffic groups transferred, no unauthorised writes and retained viable recovery |
| 4 · Run competing controllers at scale | Vary sites, devices, memberships and fan-out. Overlap maintenance, shared releases and membership. Replace the broker, worker and provider, expire grants and delay results | Bounded queries and work, exact version conflicts, scoped invalidation, no unsafe admission and recovery across every crash boundary. Independent domains progress |
| 5 · Mix engines | Place a tenant declaration beside native work on one pair. Attempt overlapping, disjoint and apparently disjoint changes that share a save or availability constraint | The admitted footprint covers generated and indirect changes. Disjoint work can proceed within its claims. All views explain intended, realised and served state |

### Measuring the scale gate

Use reproducible seeded inventories, including one small pair, a two-site example and a larger synthetic population. Record the seed, per-site distribution, active selector domains, shared resources and visible subset. Hold the selected slice constant while adding unrelated sites. Compare rows read, provider calls, plan size, invalidated roots, duration, queue depth, retries and peak memory against declared budgets. A global dependency legitimately widens the slice. Require an explanation of that edge.

For each trial compare to a serial reference history of the same accepted changes. Check unique external allocations and submissions, exact projection edges, minimum observed capacity including unknown effects, no hidden-row disclosure and no use of expired authority. Inject lost acknowledgements on both sides of durable commit. Vary controller ordering and relative delays. A timed-out trial is incomplete. An automatic retry passing later cannot erase an invariant violation.

The initial stock set, supported build matrix, host-specific approval limits, retention windows and measured performance budgets require qualification. Every binding must support writing complete integrations from scratch. The host owns recurring work.
