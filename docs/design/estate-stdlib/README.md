# Estate standard library and portable definitions

**Implementation specification · draft 3 inputs · design only**

**[CARS](cars.md) governs BIG-IP Control and Control Offsite.** Consistency comes first. A successful job must demonstrate functionally equivalent configuration everywhere it is required, with explicit differences for role, site and member. Within that constraint and what the systems can actually support, honour the latest accepted intent. Recover through failures before optimising speed.

[Start the implementation plan](implementation.md) · [Pick a bounded task](implementation/tasks.md) · [Test the results](implementation/conformance.md)

A workload describes one running application. A native onboarding definition describes what a device or group must be able to do. A shared definition describes something other owners can use. **Each is portable. The estate gives each one its meaning on particular equipment.** The same planning interfaces apply to all three.

**BIG-IP is the only initial device target.** The common model leaves room for other network devices. Switches, routers and firewalls contribute observed path constraints in this design. Their configuration stays with the external owner.

An operator should be able to answer five questions before allowing a change. What requested this? Which system has authority to answer? Which values are already ours? What will be written, by whom and where? If the process disappears after a write, how will another process find out what happened?

## Design baseline

**BIG-IP Control can complete a deployment by itself.** On a pair, [one SDK call](implementation/driver.md#one-pair-from-an-empty-start) resolves the assignment, installs or reuses the required shared resources under their owners, deploys the workload and updates DNS. If any mandatory installation fails, no workload configuration is submitted. The same SDK lets a host control each dispatch. A successful deployment satisfies its [dependency in the SDK](planning.md#deployment-success-and-handover). The SDK reports the eligible successors and their inputs. A simple caller can proceed. Control Offsite can wait for an application probe, a maintenance window, a capacity check or a human decision before asking for the same next step. A controller hold leaves the successful deployment intact.

Read the examples in two layers. Configuration, ownership, output binding and deployment results describe the SDK. Live service tests, approval workflows, coordinated traffic changes and ongoing recovery describe the [reference host](review.md#ownership-during-one-change).

This is a pre-production redesign. Adopt one input format and one set of SDK contracts. We can replace the current native document, public method signatures and stored trial formats together. There is no requirement to read earlier drafts, provide old method aliases, build a converter or run two planners. [The SDK mapping](integration.md) identifies behaviour worth reusing and entry points we can remove.

**A single assignment binds each root.** The [four estates](examples/README.md) contain roles and rules. [Observed membership](examples/placements.yaml), actual writers, placement claims and [the assignments](examples/assignment.yaml) have separate lifetimes. A workload declares the outcome it needs. Only the selected recipe and authority determine whether the plan needs to reserve, order, issue a challenge, commit or inspect.

Draft revisions describe a complete set of trial inputs. Rerun a changed trial from freshly validated inputs. Keep exact identities, approvals, ownership, leases and receipts within a run and across its later sessions. Once a test has sent an external request, settle it against the original authority before discarding its ledger. Replacing a schema never releases an address.

## Decisions to test

The proposed first milestone is a read-only, hand-managed pair. Agree on the planning, evidence and execution contracts before expanding the provider matrix. The [ordered task list](implementation/tasks.md) assigns each acceptance scenario to an implementation and test boundary. The [five implementation gates](review.md#implementation-gates) describe what would count as evidence. None is claimed complete here.

| Design decision | Worked test |
|---|---|
| [Resolve the dependency graph from estate inputs](planning.md#resolve-dependencies-from-the-estate) | Change [one inventory relationship](examples/README.md#same-estate-different-lookup) without changing the workload or estate. Explain why East can now install ingress while DNS still waits |
| [Deploy from the inside out](planning.md#inside-out-deployment) | Install a missing [shared dependency](shared-releases.md#on-demand-installation) with Shop. One unfinished T2 deployment blocks T1. Four successes make T1 eligible even if the host is waiting on a probe |
| [Replace placement and delivery independently](admission.md) | A new broker can deliver the same work to another permitted agent. A different target requires a new placement decision |
| [Coordinate service continuity in the host](continuity.md) | Maintenance and pool replacement affect different native keys but cannot both remove the last spare path under the example controller policy |
| [Version shared projections independently](shared-releases.md) | Renew a leaf across two sites, retain the previous attachment and hold a site still serving the wrong leaf |
| [Prove the complete traffic path](examples/four-tier.md) | The same Shop workload can use an HA pair or an estate with separate T3 SNAT pairs, priority failover and observed return hops |
| [Enforce scoped reads and replay](inventory.md#scoped-views-and-links) | A changed grant invalidates both the visible snapshot and its stream position |
| [Hand over to external agents](maintenance.md) | Return the next eligible action and let the host hold it without redeploying its predecessor |
| [Check the authoring boundary](examples/authoring.md) | Add Help alongside Store without editing a shared policy, placement rule or estate. Replace the appliance without republishing either assignment |

For the reasoning behind these changes, compare the [original critique](critique.md) with the [decisions and remaining tests](review.md#response-to-the-first-review). The critique describes the earlier revision linked from its evidence. The revised fixtures are the proposed starting point.

## Start here

**For implementation, begin with [CARS](cars.md) and the [implementation plan](implementation.md). For integration authoring, begin with [the provider API](provider-api.md).** A customer can replace one function or [write an entire provider from scratch in any binding](bindings.md). A stock implementation handles a common source. A recipe shows how to combine sources and policies. Neither a vendor SDK nor a particular enterprise's architecture defines the interface.

| Review question | Detail |
|---|---|
| How much must I implement to plug in my own source? | [Small interfaces and a worked substitution](provider-api.md) |
| What can a user define, compose and override? | [Definitions and composition](definitions.md) |
| What belongs in the common network model and what belongs to BIG-IP? | [Device boundary](device-boundary.md) |
| What does an application or platform team actually write? | [Portable authoring](examples/authoring.md), [Shop examples and expected plans](shop.md) and [input documents](examples/README.md) |
| What does each member receive, including the idle peers? | [Nine pair, GTM and global selections](examples/device-views.md) and [three further selections with separate T3](examples/four-tier.md#physical-device-results) |
| How would I adapt an integration for my environment? | [Provider recipe cards](examples/provider-recipes.md) |
| What operations can any definition request? | [Interfaces, records and extensions](interfaces.md) |
| Which fields must providers accept and return? | [Domain records and source selectors](records.md) |
| How do I find and understand objects supplied by the vendor? | [Vendor catalogue, effective settings and lookup](vendor-catalogue.md) |
| Can we plan against a saved inventory, a QKView or a large remote index? | [Inventory scopes, coverage, publication and retrieval](inventory.md) |
| How does this fit the existing BIG-IP application and estate APIs? | [SDK mapping and worked integration](integration.md) |
| Which system owns each fact? How do we keep IDs and names? | [Identity, bindings and sources of truth](identity.md) |
| Can we reserve the last free IP safely and reuse it next month? | [Capacity, reservations and recovery](reservations.md) |
| How does verified information from one step become an input to another? | [Planning, rendering and feedback](planning.md) |
| How does a new or existing device become eligible? | [Native onboarding in two estates](onboarding.md) |
| What ships, how do integrations behave, and what can customers replace? | [Standard library catalogue](library.md) |
| Can I write a whole integration from scratch in any binding? | [Language implementations and conformance](bindings.md) |
| Where does Control Offsite plug in? What would invalidate this design? | [Host review and acceptance scenarios](review.md) |
| Which earlier assumptions were challenged? | [Critique of draft 1](critique.md) |

## One planning model

```text
                     selected estate + assignments
                inventory, authorities, rules, providers
                                 |
  onboarding  ----\              v
  shared      -----+--> expand requirements --> place --> propose
  workload    ----/         ^                     |           |
                             \---- pinned answers --+          |
                                                              v
         host supplies facts or runs approved preparation operations
                                                              |
         verified outputs --> concrete preview --> admit --> execute
                 ^                       |                      |
                 +----- next stage ------+---- verify & record -+
```

Every arrow across an authority boundary carries a typed request, a scoped answer or a receipt. A review of a proposed placement can be useful with an unresolved address. An executable device change requires the exact address and a checked baseline. A host may perform the steps in one invocation when it already holds all the evidence and approvals.

**The caller owns time between invocations.** BIG-IP Control can answer a question, calculate a plan, run a bounded part of an admitted operation, verify it or tell the caller what it still needs. It installs no daemon, watcher, renewal schedule or refresh loop. An AWS instance change on Tuesday has no effect until the customer's daemon, Control Offsite or a person supplies new evidence and requests work. A timer or event subscription in a host remains that host's responsibility.

**The first write follows deployment success.** Estate lookups resolve the actual producers. In the [Shop trace](shop.md#stage-trace), shared releases and private services feed T2. Successful T2 deployments make T1 eligible. Successful virtual server deployments make service DNS eligible. The [host may wait longer](shop.md#one-missing-proof). Final job success requires the [configuration evidence](cars.md#evidence-contract) for every member and relationship, including verified reuse. Withdrawal follows references in reverse.

### The two-session test

1. Shop asks for one public address at East, shared by HTTPS and the HTTP redirect. No previous allocation exists. A read suggests one address remains. Two concurrent requests could see it.
2. The approved preparation stage claims the logical slot, records one operation and asks the selected allocator to reserve. It verifies the returned record and publishes the held address as a plan output. A lost reply leads to inspection.
3. The next preview shows the actual listener destinations on the selected authority. The approved deployment verifies the listeners, establishes lasting allocation rights and only then permits dependent public exposure. The host retains the binding and receipts.
4. A later invocation starts with the same logical slot. It reads the durable binding and the allocator's record. Even if the prefix now has zero free addresses, the existing listener can still be planned. A different owner or missing record blocks the change.
5. The host reports changed AWS membership. The next plan can change only the affected pools if all other evidence is still sufficient. It neither orders another certificate nor creates another IP or identity. Stopping the host after step 3 leaves the library idle.

## Decisions proposed for review

| Decision | Consequence |
|---|---|
| One set of typed operations for every root | A site lookup, a certificate request or a name rule is defined once. The estate grants access separately for each purpose and owner. |
| Separate definitions, assignments and observed state | An onboarding template contains no hardwired peer, switch port or device address. A service definition contains no assumed tier count. A host may supply an explicit binding for small estates. |
| Each source has authority over a scoped fact or field | The deployment ledger remembers relationships. It cannot certify current IP ownership, device readiness or the contents of an external registry. |
| Pure planning with explicit preparation stages | Read-only previews have no hidden reservations. Unknown values that change a write produce a subsequent exact plan. There is no mutable approved template. |
| Immutable references and explicit ownership | A policy owner can release a policy independently. A consuming plan can include the authorised owner’s installation stage and wait for its successful deployment. The consumer cannot patch or delete another owner’s object. |
| Customer-defined IDs, bindings and rules | IDs can come from an existing service. Human aliases, native names, physical identity and control rights remain independently verifiable. |
| Full provider authoring in every binding | Ship stock providers once in Rust. Let customers implement any integration from scratch, including writes, inspection and recovery, using only the public binding and their own clients. [Prove this with stock modules disabled](bindings.md). |
| External scheduling | The SDK returns dependencies, evidence expiry, outstanding work and suggested wake conditions. The user decides when to run again. |

## Fit with this repository

This draft draws on the [intent API](../api/intent.md), [estate definition](../estate-definition.md), [application schema](../application-schema.md), [planning rules](../planning.md) and [execution contracts](../execution-contracts.md). It uses the existing meanings of [identity](../naming.md), [secrets](../secrets.md), [host operations](../reconciliation.md) and [common records](../api/README.md). Where this proposal changes a contract, the new design takes precedence for the trial. The [repository checklist](../../plan.md) tracks other SDK work. This proposal has its own [implementation sequence](implementation/tasks.md).

| Current seam in this checkout | Proposed addition |
|---|---|
| [Native document](../../../crates/application/src/native.rs) and [compiler](../../../crates/application/src/native/compile.rs) support pack expansion, binding names, literal and derived dimensions, scalar deferred inputs and compilation for sites | Supply typed collections, proof-bearing outputs, durable bindings and explicit approval boundaries. Replace the scalar-only input model and update its callers in the same change. |
| [Native tables](../../../crates/application/src/native/tables.rs) and [bridges](../../../crates/application/src/native/bridges.rs) describe entries and particular cross-object relationships | Add separately released definitions and evidence of the exact native projection. Preserve per-kind semantics, ownership and unlisted entries. |
| [Observed classification](../../../crates/adaptor/src/inventory/classification.rs) recognises an explicit marker on a supported kind | Add build-specific vendor lookup, field inheritance, applicability, observed deviations and coverage. Keep the existing unknown result when evidence is insufficient. |
| [Application associations](../../../crates/application/src/association.rs) resolve in both directions with provenance and coverage | Relate service IDs to these observations. Keep issuance, linking and control rights separate from lookup. |
| [Execution allocations](../../../crates/execution/src/allocation.rs) already support durable reservation and recovery | Resolve a stable business slot back to that journal and the authoritative allocation in a later session. |
| [Estate calls](../../../crates/estate/src/call.rs) and [placement](../../../crates/estate/src/snapshot/place/mod.rs) support questions and selection | Typed operation descriptors, answer provenance and a durable handoff for effects. No I/O inside placement search. |
| [Placed planning](../../../crates/orchestrator/src/estate/placed.rs) takes an already-rendered manifest | Define the expansion, placement, feedback and rendering passes which produce concrete input. Missing observations cannot count as absence or ownership. |
| [Traffic allocation](../../../crates/orchestrator/src/estate/allocation.rs) changes weights | Keep traffic weights separate from external reservations, leases and persistent resource bindings. |
| [Baseline planning](../../../crates/planner/src/baseline.rs) and [device onboarding](../layers.md#baseline) describe device operations | Select the required operations from a portable onboarding definition plus the estate, then qualify each capability for the actual target. |

All document fields, operation names and wire examples under this directory are proposed unless identified as existing. They describe contracts, independent of packaging. They do not assert support for a vendor version, a BIG-IP write path or a Control Offsite deployment. The examples contain synthetic observations and no secrets.
