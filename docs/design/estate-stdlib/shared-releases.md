# Shared definitions, projections and consumers

[Design index](README.md) · [Forms and composition](definitions.md#shared-body-and-lifecycle) · [Service continuity](continuity.md)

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

The publication operation controls selection. It does not write a device. Device preparation and activation run through the same admission, continuity and verification contracts as application changes. Inspect uncertain publications by operation and generation. An owner may mark a projection unsafe for new use and notify the host even when it cannot yet remove the existing attachment.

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
3. **Prepare.** Prefer separate keys for old and new. The owner installs, applies and verifies the new representation and records the installation obligations. Qualification can require a test attachment in an isolated path. A proof that requires actual production traffic remains a subsequent consumer gate.
4. **Publish.** Atomically advance the eligible head against its expected version. Authorise a pending consumer edge before a new attachment can exist. A retiring projection rejects new edges. A publication race returns a conflict and forces reevaluation.
5. **Move.** The consumer authorises the exact attachment change, acquires shared continuity and native claims, switches traffic within its limits and verifies service. Keep the prior edge during uncertainty. On success mark the new edge active and the old one retained under its rollback policy. Resolve split success by target.
6. **Retire.** Fence the accepted lifecycle epoch against new attachments. Query all owners and reverse references, including outside consumers. Verify drain, expiry of rollback needs and lack of unresolved effects. Only the owner may remove an owned representation and confirm absence. Preserve evidence and a tombstone.

**In-place mutation is a distinct case.** If the key must stay fixed, consumers on that key can change immediately at apply time. Take an exclusive barrier against attach and retire, ensure complete impact coverage, obtain every required authorisation and reserve the combined service exposure before writing. A consumer pinned to the old value can veto the change. Use a different key or hold. Record old and new revisions against the same key with disjoint effective intervals. A history row cannot make an overwritten installation physically available for rollback.

### Worked renewal with an unchanged definition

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
