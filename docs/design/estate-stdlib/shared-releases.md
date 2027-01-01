# Shared definitions, projections and consumers

[Design index](README.md) · [Forms and composition](definitions.md#shared-body-and-lifecycle) · [Service continuity](continuity.md)

**Before the first workload write**, require every mandatory installed export in the [resolved workload closure](implementation/compiler.md#construct-the-graph) to have a current usable owner projection on all selected targets. Include transitive requirements. The [pair failure cases](implementation/conformance.md#fault-definitions) count every attempted write. An HTTP profile can remain installed after WAF failure while Shop has zero device writes. An installation unrelated to Shop is outside the join.

**Two milestones.** The SDK can use an installed resource after its owner's declared deployment succeeds and the exact export is available. The installation contract can cover native apply, readback or sync. Selection still requires an authorised pin and ownership. An optional controller can separately require test attachments, production traffic evidence, service continuity and rollout approval. Those checks govern the controller's next call and never redefine deployment success.

A security owner releases a policy. A certificate owner rotates a leaf. A group owner refreshes a set of addresses. Each can move at its own rate while the application still requests the same service. This contract identifies the exact values, installation and consumers at every step.

## Two revisions and a verification record

| Identity | Immutable contents | Successor needed when |
|---|---|---|
| Definition revision | Owner, type, exports, source and validation policy, compatibility, allowed consumers, allowed representations and update rules | The contract, policy or declared content changes |
| Projection revision | Exact resolved inputs and provenance, selected values, representation, target scope and generation, effective fields, native keys, compiler version, dependencies, approved footprint and material digest | A resolved value, identity, significant dependency or effective representation changes |
| Verification record | Projection pin, observed state, required facets, member identities and epochs, proof time, expiry and coverage | Evidence must be renewed, a peer changes state or a discrepancy is found |

Allocate a projection revision when creating a concrete candidate. Keep it immutable. Only a **verified** projection with a permitted lifecycle state can be selected for new use. Publication records the acceptance decision and the verification references separately from its immutable contents. This avoids changing the meaning of the pin as installation proceeds. A heartbeat or a fresh proof of the same effective state creates a new verification record only. Retain the source observation revision independently even when the effective digest is unchanged.

```text
DefinitionPin = (domain, owner, sharedId, definitionRevision, export)
ProjectionKey = (definitionPin, authority, targetScope, representation, variant)
ProjectionPin = (projectionKey, projectionRevision, materialDigest)
Attestation = (projectionPin, evidenceVector, coverage, predicates, result, expiresAt)
ConsumerEdge = (consumerAssignment, incarnation, component, attachment,
                projectionPin, releaseEpoch, accessMode, selectionPolicy,
                state, edgeVersion, retainsUntil?, evidenceRefs)
Selection = Exact(projectionPin) | Track(definitionPin, updatePolicyPin, bounds)
ReleaseHead = (projectionKey, channel, acceptedProjection, epoch, expectedVersion)
```

The material digest protects equality and integrity. It cannot replace the revision, owner, native key or authority. Keep immutable mappings of any provider-issued version and generation even when two versions have identical payloads. Scope a family of projections per target. An East proof never qualifies West. Use a release manifest with exact member pins and a gate if a change must be coordinated across several authorities.

**Value and template.** Pin the immutable value or template. If resolution depends on a changing source, freeze the effective value and its input evidence at the consumer. A template's derived native instance belongs to the consumer. It has no borrowed installation unless it explicitly imports one.

**Installed.** The owner publishes and verifies a projection. The consumer obtains an attachment edge. A materialisation can contain multiple native objects with different module semantics. A group rendered into an LTM data group and a firewall address list needs a projection proof for each. If one representation loses relevant data, refuse it even if the collection names match.

## On-demand installation

**A workload can be the first consumer on an empty device.** A request to deploy Shop includes the work required to install its shared dependencies. `as: borrow` means the shared owner controls the installed object. The installation can be new. A value contributes fields and a template produces a consumer-owned instance. Follow installed imports inside either one recursively.

The estate supplies a deployment policy for installed resources. Check it against the release owner's constraints, the authenticated assignment and the consumer's permission to use the export. A rule can narrow scope and choose a delivery mode. It cannot grant a write. Resolve the matching release assignment by exact definition pin, owner, estate, effective target scope, export and representation. Names such as `release-shop-waf-pair` are fixture labels. An ambiguous match blocks the plan.

| Deployment mode | What happens when the exact installation is missing |
|---|---|
| `on-demand` | Add an owner-controlled prerequisite for each selected authority that needs the export. Prepare only reachable dependencies |
| `eager` | The owner's release targets the declared estate scope independently. Join the required part of that release or request its completion. A consumer cannot widen it |
| `preinstalled` | Require fresh proof of an existing installation. Report the missing dependency without scheduling a write |
| `external` | Return the request and proof contract for the external owner. Resume from a verified result under the same pins |

With no authorised installation policy, use `preinstalled`. A vendor parent uses the [vendor lookup and target qualification](vendor-catalogue.md) even when its child is installed on demand. A name match or incomplete inventory never proves either ownership or absence.

### One request, separate authorities

1. Walk the actual references from the root and expand the chosen estate path. For each required export, select the exact prior binding or resolve an eligible release. Reuse an attested installation, renew stale evidence for unchanged material or inspect an uncertain prior operation before proposing creation. Do not silently adopt a foreign object or substitute a new head for a pinned revision.
2. Where an installation is needed, use `catalogue.project` under the matched release assignment. Resolve its inputs, parents, data groups and other requirements by the same rules. Bound depth and fan-out. Reject a cycle with its reference chain. Charge all generated objects and any overlap to the placement before sealing it.
3. Group compatible demands by owner assignment and incarnation, `ProjectionKey`, effective inputs and exact material. Use one conditional installation claim per target and revision. Two simultaneous consumers of the same candidate join the same operation or wait and re-read. Different desired material on one native key requires [impact assessment](#publication-migration-and-retirement). Never let the first consumer become the owner.
4. Return one dependency graph for review. Each new installation runs as a separately authorised stage with its own principal, footprint, approval and recovery. A managed host can add a continuity reservation. The host can route those stages to different workers. A missing grant leaves the dependent work waiting or blocked. A missing external prerequisite returns `NeedsDependency`. The library starts no background task.
5. Apply and verify each producer, publish its exact installation for selection and use a conditional pending edge before attachment. A new material result fixes the next exact candidate. A matching proof for an already fixed pin can satisfy an [evidence gate](planning.md#two-ways-to-consume-an-output). A controller can verify effective use through the listener before counting that path as serving.

For example, two selected T2s need the same WAF definition. One has a valid installation. The other needs an approved parent and child. The plan shows one reuse, two ordered security installations on the second authority and two attachment checks. Both listener deployments must succeed before the SDK offers the dependent ingress work. A controller may also probe both listeners. If a security write succeeds and Shop subsequently fails, the release and its evidence remain attributable to security. Retry starts by inspecting that installation.

At the last detach, `retain` keeps the resource available and `owner-managed` awaits an explicit retirement decision. With `while-required` the planner may propose retirement once all uses clear. With `retire-after` the host must also supply evidence that the specified grace period has elapsed. The owner still fences and verifies retirement in every case. The grace period never overrides a rollback edge. An application rollback cannot delete another consumer's dependency.

## Stable owner and consumer ports

| Port | Input → outcome |
|---|---|
| `catalogue.get` | Exact definition pin → immutable export and compatibility rules |
| `catalogue.project` | Definition, accepted input vector, target and pack → concrete candidate plus obligations and footprint |
| `projections.resolve` | Exact selection or tracking policy, consumer and target → exact pin, attestation and head epoch, or missing proof |
| `projections.compare` | Current and proposed pins, effective consumers and delegation → classified differences, affected edges and required authorities |
| `projections.verify` | Pin, member set, observations and required predicates → scoped attestation or gaps |
| `projections.promote` | Verified pin, previous head and epoch, expected consumer revision and decision → conditional publication receipt |
| `catalogue.consumers` | Pin or native projection, scope and cursor → active, pending, uncertain, external and retained edges with coverage |
| `relationships.attach / detach` | Edge, expected lifecycle and edge version, owner permissions and evidence → conditional transition |
| `catalogue.begin_retire / finish_retire` | Pin, lifecycle version and live-use proof → fenced retirement or refusal |

The publication operation controls selection. It does not write a device. Device preparation and activation run through the same admission and native verification contracts as application changes. The controller applies its continuity policy separately. Inspect uncertain publications by operation and generation. An owner may mark a projection unsafe for new use and notify the host even when it cannot yet remove the existing attachment.

### Exact selection and delegated tracking

```yaml
fixed:
  definition: {id: platform/http, revision: "4", export: profile}
  authority: east-edge
  selection: {mode: exact, projection: http-east-19}
managed:
  definition: {id: platform/shop-identity, revision: "6", export: server-identity}
  authority: east-edge
  selection:
    mode: track
    policy: routine-renewal@3
    allowChanges: [leaf-version, chain-version, compatible-key-generation]
    preserve: [owner, issuer-policy, names, custody, role, trust, target, selection-behaviour]
    require: [valid-chain, matching-key, peer-convergence, served-leaf]
    rollbackSeconds: 3600
```

These are selection fragments. Full pins include scope and material digest. A plain installed import in the [Shop workloads](examples/workloads.yaml) resolves once to an exact projection under the assignment. On a later invocation start with that binding. A different head requires an explicit migration or a pre-existing tracking policy. Authoring may suggest the newest compatible projection for a new unbound consumer.

A tracked definition still has an exact definition revision. Evaluate each proposed advance against **both** owner policy and each affected consumer's delegation. Materialise an exact child plan, run admission and retain the policy decision. A change to a service socket, exposure, control owner, attachment semantics, selection behaviour or undelegated field requires a decision for each affected assignment. A release to a channel cannot rewrite an approved run. A separate policy for moving between definition revisions must first resolve and approve the new definition and any migrations.

## Publication, migration and retirement

1. **Resolve.** The host supplies a fresh issuer, DNS or directory observation. Check coverage, identity and consistency. An unchanged effective projection can refresh evidence. Changed material produces a candidate. An input source or owner can change without altering a string value. Preserve attribution.
2. **Assess.** Compute reverse impact across all represented keys, modules and scopes. Include inherited effects, generated objects, outstanding operations and rollback edges. A partial result can inform review. Missing consumers prevent a claim that an in-place replacement is safe.
3. **Prepare.** Prefer separate keys for old and new. The owner installs, applies and verifies the new representation and records the installation obligations. Qualification can require a test attachment in an isolated path. A test that requires production traffic belongs to the controller’s subsequent service decision.
4. **Publish.** Atomically advance the eligible head against its expected version. Authorise a pending consumer edge before a new attachment can exist. A retiring projection rejects new edges. A publication race returns a conflict and forces reevaluation.
5. **Move.** The consumer authorises the exact attachment change, acquires shared continuity and native claims, switches traffic within its limits and verifies service. Keep the prior edge during uncertainty. On success mark the new edge active and the old one retained under its rollback policy. Resolve split success by target.
6. **Retire.** Fence the accepted lifecycle epoch against new attachments. Query all owners and reverse references, including outside consumers. Verify drain, expiry of rollback needs and lack of unresolved effects. Only the owner may remove an owned representation and confirm absence. Preserve evidence and a tombstone.

**In-place mutation is a distinct case.** If the key must stay fixed, consumers on that key can change immediately at apply time. Take an exclusive barrier against attach and retire, ensure complete impact coverage, obtain every required authorisation and reserve the combined service exposure before writing. A consumer pinned to the old value can veto the change. Use a different key or hold. Record old and new revisions against the same key with disjoint effective intervals. A history row cannot make an overwritten installation physically available for rollback.

### Worked renewal with an unchanged definition

This example follows the controller through a service rollout. If West installs the correct material but serves an unexpected leaf, the controller holds further release. A terminal success in the deployment journal remains a success.

| Step | Owner view | Application view |
|---|---|---|
| Initial | Definition 6, East projection 41 with leaf L7, West projection 15 with L7 | Shop revision 3 has two active attachment edges |
| New material | Issuer returns L8 under the same policy. Propose East 42 and West 16 | Same application and definition revisions. Two exact candidates need independent target evidence |
| East succeeds | East 42 verified, published and attached | East serves L8. Keep 41 while rollback and old sessions require it |
| West reports L7 after changing the attachment | West 16 is installed but its served obligation fails | Hold further activation, retain 15 and the uncertain edge to 16. Inspect the actual serving path |
| Old leaf becomes invalid | Mark L7 unusable for recovery regardless of retention | Requalify. Repair West forward or withdraw according to the continuity policy. Restoring 15 is forbidden |

This uses a separately managed identity as an alternative to the workload-owned issuer in Shop. A system can expose the same selection and proof rules for both. In a block-list example, definition 9 may publish 101 and 102 after two accepted source snapshots. A collection reordering alone can reuse 102. An authoritative removal narrowing protection must satisfy the security owner's removal and consumer policies.

## When a refresh fails

| Input failure | Existing accepted service | New use and retirement |
|---|---|---|
| Additional endpoint cannot be verified | Keep existing verified members within their freshness policy | Exclude the addition. Hold if the minimum cannot be met |
| A prior backend disappears in a partial page | Preserve its existing configuration. Independently validate active service health | No inferred removal. Require authoritative absence, stabilisation and drain |
| Complete evidence of unsafe or departed backend | Evaluate immediate isolation and service capacity under explicit incident policy | Do not keep using an unsafe member just because the prior set is retained |
| DNS answer stale or source inaccessible | Permit only the specified stale-use interval for that source, consumer and operation | No new attachment from expired proof. No withdrawal from an ambiguous negative |
| Security feed unavailable | Apply the owner's bounded maximum age and declared action on breach. Preserve older evidence for audit | Fail closed, block promotion or invoke a separately approved isolation plan as specified. Never replace with an unproved empty list |
| Certificate refresh fails | Continue only with an identity still valid, trusted, authorised and within its remaining-lifetime policy | Revoke eligibility on explicit revocation or expiry. Retention gives no right of use |
| Consumer index incomplete | Maintain safety protections and expose a scoped gap | No final retirement, in-place update or last-user assertion |

Use a policy per purpose with maximum age, expiry authority, permitted existing use, conditions for new use, severity, escalation and allowed mitigations. The library emits a deadline and blocked or admissible actions. The host schedules refresh, renewal, isolation or human intervention.
