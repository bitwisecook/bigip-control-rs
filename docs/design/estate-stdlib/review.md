# Control Offsite review and acceptance scenarios

[Design index](README.md) · [Provider API](provider-api.md) · [Shop examples](shop.md)

This is a proposed integration boundary for review with Control Offsite. It builds on the public [host API](../reconciliation.md), [execution protocol](../execution-contracts.md) and the existing shared-group handoff. It makes no claim that a particular private service already exports these methods.

## Ownership during one change

| Concern | BIG-IP Control and its standard library | Host, including Control Offsite |
|---|---|---|
| Authoring | Typed definitions, source maps, composition, diagnostics and projection rules | Editors, user permissions, publication, version history and artefact custody |
| Provider selection | Contracts, stock implementations, validation and explicit question batches | Configure instances, route workers, delegate scope or supply equivalent snapshots |
| Dynamic changes | Compare supplied answers, identify affected dependencies, plan a bounded update | Watch or poll, debounce, recover feed gaps, select refresh intervals and initiate a request |
| IDs and IPAM | Typed requests, proposals, evidence requirements and transition rules | Choose issuers, operate the durable service or embedded store and retain cross-source bindings |
| Shared resources | Derive the target representation and verify the exact pin | Independent release owner, scheduling, consumer coordination and retirement |
| Onboarding | Resolve the portable baseline against an estate and qualify the resulting units | Admit physical targets, supply bootstrap evidence, schedule maintenance and invoke recovery |
| Device operations | BIG-IP semantics, checked previews, qualification, gated attempts and verification | Authorise scope, retain evidence, route workers and present decisions |
| Approval | Bind exact digests, prerequisites, expiry and recovery policy | Choose human or automated policy and own its decisions and audit trail |
| Continuing operations | Return expiry, pending inspections, affected scope and safe next actions | Schedule certificate renewal, lease renewal, membership refresh, drift checks and resumption |

The customer can embed the existing reducer and journal, supply equivalent services, or consume a plan with an external executor. Choose one durable owner of each conflict domain. Never run two writers against overlapping claims with independent histories.

### What the daemon needs from a bounded invocation

```text
HostRequest = (requestId, mode, principalRef, assignmentRef, desiredRevision,
               expectedDeploymentVersion, suppliedSnapshotRefs, priorBindingRefs,
               acceptedOutputRefs, runRef?, approvals?, suppliedTime, budget)
HostResult = (status, observedDeploymentVersion, candidateRefs, nextQuestions,
              dependencyRequests, acceptedFacts, dependencyIndexDelta,
              verifiedBindingChanges, outstandingAttempts, protectedResources,
              evidenceExpiries, suggestedWake?, redactedDiagnostics, traceRef)
Dependency = (authority, bindingRevision, selectedScope, selectorType,
              predicateDomain, consumedFields, affectedSubjects, inputRevision,
              expiry?, requiredConsistency)
```

An accepted result can be paged and persisted. Disclosing a dependency is subject to the same scope as the source. Keep a safe rescan scope when a predicate is opaque. A name selector for AWS must match an instance that did not exist in the previous answer. An index of old instance IDs alone is insufficient.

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

## Acceptance scenarios

These are intended tests of the design. They have not been run against live providers or devices.

| ID | Exercise | Required result |
|---|---|---|
| A01 | Bind the three unchanged Shop revisions to the three estates | Match the [nine combinations](shop.md#the-nine-expected-combinations), identities, scope and visibility |
| A02 | Bind onboarding 7 to an HA pair and a standalone L7 target | Distinct attachments and group operations. Missing physical identity blocks even a matching IP |
| A03 | Drop the WAF release on one T2 | No consumer writes the policy. Only verified targets count |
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

## Suggested review order

First agree on what each reusable interface means and which facts the host can supply directly. Walk the two-session allocation example and an AWS membership change through the actual host's records. Then check shared ownership, onboarding and T2 feedback against the same model. Last, select the stock integrations and examples for each language.

An interface is ready for implementation design when a customer can describe its smallest useful implementation, its successful answer, its refusal and its behaviour after failure. The first implementation milestone, vendor versions, package names, storage engine, private service routes and delivery timetable remain open.
