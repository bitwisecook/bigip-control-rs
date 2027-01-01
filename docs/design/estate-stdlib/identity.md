# Identity, bindings and sources of truth

[Design index](README.md) · [Reservations](reservations.md) · [Operations](interfaces.md)

Durable identity has to survive a new process, a rename, provider rotation, HA failover and a change of topology. It must also distinguish a rebuilt service from an unrelated later use of the same name.

## Assign authority per fact

| Fact | Authority for this example | What the deployment store keeps | Permitted maintenance |
|---|---|---|---|
| Intent, desired version and assignment | Application repository or Control Offsite | Accepted revision, incarnation, digest and source paths | Owner submits a successor or proved tombstone |
| Shared contents and releases | Policy or artefact owner | Pin, expected projection, verified release, consumer edges | Owner publishes and independently retires |
| Site, tenant, physical identity and planned connectivity | NetBox or customer inventory | Scoped IDs, snapshot references, joins and conflicts | Inventory writer updates explicitly owned fields |
| Actual build, modules, peer state and observed objects | Device observations from the selected authority | Evidence, observation scope, revision and expiry | Device worker applies a checked unit and reads it back |
| Stable application and service IDs | Local or external identity registry | Issuer, namespace, allocation key, canonical ID, aliases and receipt | Registry issues, links or tombstones conditionally |
| VIP ownership and availability | IPAM for that address space | Slot, provider record, allocation epoch, address and consumers | Reserve, inspect, commit and release through that authority |
| Membership candidates | EC2, DNS, NetBox, Consul, Kubernetes or a supplied snapshot | Selector, source identities, revision, effective members and coverage | Source owner changes membership. A host supplies a later observation |
| Installed members | BIG-IP authority | Expected projection and last verified set | Approved device operation |
| Certificate status and key custody | CA, certificate registry and key owner for their respective facts | Issuer, version, public fingerprint, key handle and consumption | Separate order, rotation, binding and retirement |
| Published name | Authoritative DNS owner for zone, view, owner and type | Prior RRset, owned part, receipt and verification | Authorised record change, withdrawal and observation |
| Right to write | Ownership registry, admission ledger and device grant | Claim scope, epoch, evidence, approval and attempt history | Explicit adoption, transfer, relinquishment or retirement |

Group multiple authorities in a composite answer only when the field mapping and join keys are declared. For example, inventory declares the expected site and the device reports its serial. A mismatch is a failed identity check. Last-writer-wins and source arrival order are unsafe ways to resolve it.

## Stable identities

```text
SubjectKey = (tenant, identityDomain, kind, stableSourceKey, incarnation)
ChildKey   = (parentCanonicalId, childKind, stableChildKey, childIncarnation)
CanonicalId = (issuer, namespace, opaqueValue)
Alias       = (sourceAuthority, sourceIncarnation, nativeScope, kind,
               nativeId, objectIncarnation)
LogicalId   = (deploymentKey, rootSubject, componentKey, boundDimensions)
PlacementId = (logicalId, authorityId, placementSlot)
NativeKey   = (authorityId, kindId, canonicalLocalKey)
```

Typed tuples avoid collisions between arbitrary user strings. A rendered slash-delimited string is for display. A child key includes the parent's fully qualified ID. Use stable keys for service slots such as `listener/web` or `backend/website`. Do not derive them from array indices, display names, a mutable Git path, active member, IP, desired revision or run ID. A deployment key scopes operational ownership. One business service ID may have several environment deployments if the issuer's namespace says so.

A user defines the namespace, case rules, validation, allowed issuer, parent constraints, import strategy, matching function and representation of an ID. Treat externally assigned values as opaque, including leading zeroes. A policy can map one external ID into multiple local formats. It must retain the original value and policy version. Do not allocate an ID just to preview a document.

### Initial assignment

1. Obtain a stable subject key before calling any allocator. Use the host resource UID, a persisted intake key or a source's immutable identity. If the source has only a mutable name, the host records an association before first allocation. If no such evidence exists, require explicit intake.
2. Resolve known aliases and the issuer's exact lookup. Accept a unique consistent binding. Refuse collisions, an ambiguous subject or a tombstoned incarnation. Importing an existing identity requires its authority's proof.
3. For an authorised new subject, record a pending `identity.ensure` operation. The issuer enforces subject and ID uniqueness, or an exclusive gateway provides it. Inspect the same operation on a lost reply. Verify the issued value, scope and issuer and conditionally record the binding.
4. Allocate children only after verifying the parent. Batch by issuer and parent, with a result for each child. Reuse successes after partial failure. A failed child blocks its dependants. A non-recyclable number stays recorded even when the deployment is abandoned.
5. The host can require canonical IDs only for selected kinds. Other components still have logical IDs. Local deployments can choose a deterministic namespaced ID from an immutable subject or an embedded durable issuer. A temporary ID cannot become a published name or external write key.
6. Retain the identity through ordinary revisions. A deliberate re-creation has a new incarnation. Record and protect tombstones beyond the longest replay and alias retention interval. If the external system recycles ID values, require an issuer generation or refuse reuse.

The registry can issue IDs for workloads, internal services, shared definitions and onboarding assignments. A customer may choose one primary identity and retain foreign IDs as aliases, or maintain equivalence links between independent namespaces. Store directed, attributed relationships such as `identifies`, `implements`, `memberOf` and `supersedes`. A shared IP or common site is a relationship, never proof of equivalence.

### Shop identity example

| Entity | Authoritative key | Other identities |
|---|---|---|
| Workload | `corp/services/svc-048` | Intake `commerce/shop#1`, CMDB `application/912#3` |
| Web listener | `corp/services/svc-901` | Child of `svc-048`, stable slot `listener/web#1` |
| Redirect | `corp/services/svc-902` | Distinct child using the same public address slot |
| Database | `corp/services/svc-903` | Child `listener/database#1`, private service registry key |
| Website backend | `corp/services/be-011` | Child `backend/website#1`. Its pool and monitor outlive any one requesting listener |
| East public slot | `svc-048#1 / public / east / public-east / v4` | IPAM record `735`, referenced by `svc-901` and `svc-902` |
| East web virtual | `east-edge / ltm/virtual / /Commerce/east-edge-svc-901-web` | Placement of `svc-901`, with both physical peers recorded as observers |

A query for IPAM record 735 finds the shared slot, both listeners, their root and every affected placement. A query for an origin's EC2 instance finds the memberships that reference it. That server can be a member of many services. Neither query transfers control rights.

### Minimum durable records and indexes

| Record | Key and uniqueness | Stored value |
|---|---|---|
| Identity | Unique subject and unique live issuer/namespace/ID | Parent, generation, issuing receipt, status, expected revision |
| Alias | Scoped alias with validity interval | Canonical ID or explicit relation, authority, evidence, forward and reverse versions |
| Placement and name | Placement and physical generation → native key. One live lifecycle owner per canonical native key | Rule source, policy revision, ownership claim, prior key and published-name dependencies |
| Allocation | Logical slot and generation → provider record. Exclusive physical conflict key unless explicitly shared | Owner, effective value, epoch, lease, binding state, receipts and retention |
| Relationship | Source, typed relation, target and lifecycle epoch | Pending, active, uncertain or retained reference and proof |
| Operation | Authority plus operation ID | Immutable request digest, expected state, permit, attempts, provider correlation, final receipt |
| Query dependency | Scope, provider authority, selector fingerprint and predicate domain | Affected deployments, consumed fields, accepted revisions and expiry |
| Projection write | Source target, owned paths and origin revision | Desired digest, operation, conditional baseline, observation and disposition |

Index by canonical ID, scoped alias, parent, native key including parent, allocator record, physical endpoint with space and transport, consumer and provider, and outstanding work. Scope every query before exposing candidates. Return paginated results with completeness and a consistency token. A fast external index can consume the committed record changes in order. A lagging index can help navigation. Recheck the authority before allocation, adoption, retirement or a permission decision. Loss of an index must be recoverable from the underlying records.

### Naming after placement

```text
NameRequest {
  root: (kind, stableId, canonicalId?, revision, owner, permittedLabels),
  component: (key, kind, dimensions, serviceId?, parent?, generation),
  estate: (id, revision, namingPolicy, scope, permittedFolder),
  placement: (authority, role, site, layer?, delivery, stableDeviceFacts?),
  existingBinding?, explicitRequest?, publishedConstraints?
}
NameProposal = (localKey, ruleId, ruleRevision, contributingPaths, reason)
```

On a standalone T2, stable device code `e17` can yield `/Commerce/e17-svc-901-web`. On a synchronised pair the code is `east-edge`, even when the active writer changes. Supply individual member facts for member-local onboarding objects. A shared owner's naming request uses its own identity, with no arbitrary consumer chosen as its owner.

**Example customer rule.** Register `commerce.paths@3` for `std/naming.render@1`. Its inputs are a selected identity, the estate's immutable code table and folder policy, the workload's approved service aliases and the concrete component. The institution chooses these formats. There is no global interpretation of a prefix such as `svc-`.

| Selected scope | Inputs exposed to the function | Proposal |
|---|---|---|
| Group virtual | Authority code `east-edge`, service `svc-901`, workload alias `web` | `/Commerce/east-edge-svc-901-web` |
| Member-local T2 virtual | Device code `e17`, same service and alias | `/Commerce/e17-svc-901-web` |
| Website pool | Authority code `east-edge`, backend `be-011`, alias `website` | `/Commerce/east-edge-be-011-website` |
| T1 handoff pool | Authority code `east-ingress`, service `svc-901`, projection `to-web`, port `443` | `/Commerce/east-ingress-svc-901-to-web-443` |
| Shared HTTP profile | Shared owner code `platform`, export `http`, side-by-side revision `4` | `/Common/platform-http-r4` |
| DNS publication | Allowed public zone and declared FQDN | Preserve `shop.example.com` as the DNS owner name. The local BIG-IP path uses the permitted folder |

For a new group virtual the rule takes the canonical service ID's opaque value, looks up the authority code and the component alias in the supplied tables, joins the three validated segments with hyphens, and returns the permitted folder plus the local name. Require a unique lookup at each step. Include the table revisions and exact consumed keys in `contributingPaths`. A recogniser for an existing virtual may invert the code and alias tables and consult the registry. Hyphens in values make naive splitting ambiguous. Return all supported candidates with reasons and resolve the native key against the durable binding before accepting one.

Reuse an existing verified binding first. A differing explicit requested name is a migration request. Otherwise evaluate the selected rule or explicit name, validate its type, folder, parent, reserved namespace, length, escaping and collision domain, then conditionally claim it. If shortening is permitted use a stable suffix derived from the typed identity and recheck collisions. Never append a sequence based on arrival order. A reverse recogniser returns candidates and evidence only.

### Maintaining several sources

A projection rule specifies source authority and field, target authority and fields, mapping version, direction, expected target revision, required proof, conflict policy and whether success gates activation. In Shop the registry owns `svc-901`. After verifying the East listener, an admitted operation stamps a permitted CMDB relationship to IPAM record 735. The IPAM allocation key still describes the shared slot. A failure to stamp never changes the issued ID.

Persist the source revision, target precondition, origin operation and desired digest before sending. Write only owned paths. Read back the target and advance the projection checkpoint conditionally. Ignore an echoed change only when its origin and owned material match. Report independently changed fields. For a required mapping, hold dependent gates until repaired. For an advisory one, return visible pending work to the host. A source outage never authorises cross-system replacement.

| Change or inconsistency | Required response |
|---|---|
| Rename in one source | Link the new alias under proof, preserve the old history and retain the canonical ID and native keys |
| Alias already points elsewhere | Report both scoped records, hold writes and require an approved relink |
| Missing deployment binding but provider still has the record | Restore by operation and owner proof or take the adoption path |
| New issuer or allocator | Freeze affected writes, inspect pending work, export bindings and tombstones, validate a one-to-one mapping or reviewed exceptions, switch epochs, then requalify |
| Multiple old services merge or one splits | Plan explicit successor and consumer edges. Keep retained generations and published names until cutover is verified |
| Physical replacement | Preserve the logical slot where authorised. Invalidate old-device evidence, prove the replacement identity and run the applicable baseline |
| Last source disappears | Record a gap. Retirement needs an authoritative deletion, verified scope and its own approval |
