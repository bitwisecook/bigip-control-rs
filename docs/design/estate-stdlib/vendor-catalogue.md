# Looking up vendor profiles, policies and other objects

[Design index](README.md) · [Provider API](provider-api.md) · [Shared definitions](definitions.md#shared-body-and-lifecycle)

A user choosing a parent profile needs to know what the vendor supplies, how it behaves on the selected release, whether a particular device actually has it, and which applications depend on its effective behaviour. Provide those answers through one read-only catalogue interface, usable from an editor, the planner, a support tool or a customer program.

**Example question.** “What is `/Common/http`, which fields will my child inherit, does every selected LTM have the expected parent, and what changes if we upgrade West?” The answer should show the matching kind, vendor facts, parent chain, actual values, discrepancies and gaps for each target. It must remain useful offline.

## Four sources of evidence

| Question | Authority | Limitation |
|---|---|---|
| What does this kind support? | [Schema and route catalogue](../../../catalogue/README.md), pack and versioned field documentation | A field default or advertised route cannot prove that a named object exists |
| Which objects and defaults ship? | Versioned vendor reference bundle, documented behaviour and verified clean-system observations for the declared platform | A reference describes a release context. It cannot certify this device |
| What does this target have? | Qualified live inventory or an attributed capture with a stated facet | A saved file can omit vendor objects. Coverage and capture time matter |
| Which objects may this organisation use? | Estate policy, shared catalogue owner and access policy | An approved local profile is still a separately owned object |

A reference entry, an observed object and a customer-approved object are different records. They can be linked. Each retains its identity and provenance.

## What to catalogue

The catalogue is open over registered kinds. For each family enumerate **every known shipped instance and reusable template** for the selected release. Return a coverage report for the rest. Do not maintain a short hard-coded allowlist of familiar names.

| Family | What a lookup should explain |
|---|---|
| LTM profiles | Protocol, side, parent, required attachments, effective fields, inheritance, supported overrides and incompatible combinations |
| Client and server SSL | Parent, TLS role, versions, cipher configuration, trust, SNI and default selection, dependencies and fields whose value is protected |
| Persistence, monitors, transports and services | Applicability, defaults, pairing constraints, port behaviour, parent and readiness semantics |
| LTM policies, iRules, data groups and other traffic resources | Availability, links, ordered rules where known, ownership, attachment context and unobservable dynamic references |
| WAF, ASM, APM and AFM | Installed policy versus template, dependent definitions and packages, supported inheritance, apply or activation state and revision evidence |
| BIG-IP DNS | Monitor and policy resources, compatible record kinds, context and publication prerequisites |
| Onboarding and system objects | Built-in roles, groups, platform services, protected defaults and prerequisites, with privilege and visibility restrictions |
| Extension or module resources | Package, release, module and provisioning prerequisites, creation mechanism and compatibility limits |

Presence in a family list makes no claim that a vendor ships an object of every kind. The catalogue distinguishes `shipped-instance`, `template`, `field-default`, `system-generated`, `extension-supplied` and `documented-example`. A template can seed a new owned resource if the pack supports it. An example in a manual cannot be borrowed as an installed object.

## Read and explanation contracts

```text
ProductScope = (vendor, family, product, release, build?, hotfix?,
                edition?, platform?, provisionedModules?, packages?)
VendorKey = (productScope, kindId, canonicalLocalKey, variant?)
VendorEntry = (vendorKey, form, displayName, purpose, documentationRefs,
               applicability, references, parentRefs, fieldFacts, permittedUses,
               mutabilityFacts, evidenceRefs, bundleRevision, coverage)
FieldFact = (fieldPath, type, valueOrUnknown, origin, sourceRef,
             constraints, sensitivity, applicability)
ObservedMatch = (target, authority, incarnation, nativeKey, facet, revision,
                 presence, classification, fieldEvidence, dependencies, gaps)
EffectiveField = (path, resolvedValueOrUnknown, winningSource,
                  inheritancePath, overriddenSources, uncertainty)
VendorUse = (entryRef, selectedScope, localKey, attachment, mode,
             requiredFields, comparisonPolicy, expectedDependencies)
```

| Interface | Request → result | Use |
|---|---|---|
| `vendor.coverage` | Product scope, kinds, required information → covered builds and known gaps by kind and facet | Find supported references before placement |
| `vendor.list` | Scope, kind, name or capability filter, visibility, projection and cursor → page of entries | Browse a compatible picker or enumerate all known items |
| `vendor.get` | Exact key and bundle revision → entry or scoped absence | Resolve a pinned definition |
| `vendor.describe` | Entry, requested fields and locale → purpose, settings, dependencies, constraints, source links and confidence | Explain a candidate without requiring a device |
| `vendor.resolve` | Typed selector, context, target set, policy and reference snapshot → per-target choices, ambiguities and exclusions | Select a compatible parent or existing object |
| `vendor.match` | Entry and observed records → presence, provenance, difference and remaining unknowns | Compare against running, saved or captured objects |
| `vendor.effective` | Selected object, parent graph, supported defaults and observations → per-field explanation, conflicts and gaps | Explain inheritance before applying an overlay |
| `vendor.compare` | Two product or target contexts and the consumed field set → added, removed, changed and uncertain behaviour | Preflight an upgrade or mixed estate |
| `vendor.affected` | Changed entry, field or dependency and index scope → consumers or rescan requirement | Assess blast radius across onboarded, shared and workload roots |

The first four operations are bounded reads. The next four can be pure over pinned facts. `affected` queries a scoped relationship index. Implementation may use the common `Reader` and `Function` interfaces. The catalogue cannot submit a device operation. Live facts enter through the existing inventory/adaptor read ports. Missing data requests identify the exact target, kind, projection and facet.

### Resolution and provenance

1. Filter by authorised product context, attachment side, module and native kind. An unqualified short name can match multiple kinds. Return candidates with reasons. Require an exact reference before binding.
2. Select the most specific verified match for the target. An exact build is preferred. A wider version range needs an explicit compatibility assertion for the facts being used. Never silently choose the nearest version. With an unknown build, allow exploration and label the uncertainty.
3. Resolve the full local key through the kind's namespace rules. A folder named `/Common` and a name such as `http` are not evidence of origin. Keep independent classifications for vendor reference match, observed system marker, local modification, approval and write ownership.
4. Bind an observation to target identity, incarnation, authority, build, source, facet and read scope. An observed explicit value, inherited value, documented default, redacted value, unread field and absent object have distinct meanings.
5. Traverse parent and referenced-object edges with cycle, depth and size limits. Use kind-specific inheritance. A reference is not automatically a parent. An ordered policy is not a map to deep-merge. Stop an affected calculation on inconsistent parentage, missing precedence rules or unavailable material.
6. For each requested field show the original definition, effective value, origin, winning layer and proof. A profile-supplied value can differ from a schema default. Preserve unknowns. A reset to a built-in value, clearing a value and resuming inheritance are [distinct operations](../object-model.md).
7. Compare the effective behaviour consumed by the proposed change. Return `matches`, `differs`, `ambiguous` or `unknown` per requirement. A match for one field cannot clear a gap for another. Explain why a target is excluded.

The existing [inventory classification](../../../crates/adaptor/src/inventory/classification.rs) recognises an explicit `built-in` marker on `security/log/profile` in the supported observation shape. Preserve its `System`, `User` and `Unknown` outcomes. Qualify additional evidence rules per kind, version and source. An observed system object can differ from a clean reference. An identical customer copy never acquires system provenance merely because its fields match.

### Example reference for a shared HTTP profile

```yaml
requires:
  shipped: {contract: "std/vendor@1", purpose: appliance-defaults, operations: [get, resolve, match, effective]}
values:
  parent:
    read: shipped.get
    input:
      family: bigip
      kind: ltm/profile/http
      name: /Common/http
      productScope: selected-target
      bundle: approved-reference
spec:
  form: installed
  representation: ltm/profile/http
  content:
    parent: {value: parent}
    insertXForwardedFor: false
```

The estate binds `appliance-defaults` to a versioned reference source. `selected-target` and `approved-reference` resolve to exact values for the review. The owner's native profile derives from the qualified parent. A consumer borrows that released profile independently. A workload can also borrow a verified vendor instance directly where estate policy allows. Onboarding can use the same lookup to verify a required base resource.

| Lookup in a mixed fleet | What the user sees | Planning consequence |
|---|---|---|
| East has complete parent evidence | Matching kind and consumed settings, with the local override identified | Owner can preview the derived profile |
| West has only a partial archive | Reference exists, parent not loaded, runtime unknown | Explain offline, request a targeted inventory read before admission |
| A similarly named customer profile exists | Same display name, different key or origin | Never silently substitute or adopt |
| Parent differs in one inherited field | Expected and observed values plus dependent child and policy | Hold when material. Otherwise record an explicit compatibility decision |
| An appliance has a WAF starter template | Constructor available, no installed policy proof | Require a separately owned policy creation and application |
| Release upgrade changes a default | Which child inherits it, which overrides it and which cannot be evaluated | Requalify affected projections before rollout |

For a field example, suppose a clean reference declares behaviour A, the actual parent shows B and a child explicitly selects C. Report C at the child with B as its shadowed parent and A as the reference comparison. Another child with no override inherits B only if that kind's semantics and the evidence establish inheritance. One rule that blocks B can prevent the second attachment while permitting the first.

## Acquiring defaults during onboarding and upgrades

The host can ask for one bounded, read-only capture at initial discovery, during onboarding or on encountering a new build, hotfix, module combination or installed extension. It can reuse a previously approved bundle if the evidence covers the exact need. Recheck individual targets even when their reference bundle is shared. The host chooses how to deduplicate requests, schedule retries and publish reviewed facts. The SDK describes and checks the evidence.

```text
CaptureRequest = (targetIdentity, expectedProductScope, catalogueRevision,
                  requestedKinds, requestedFacets, acceptedSourceKinds,
                  maximumBytes, maximumItems, deadline)
CaptureResult = (identityBefore, identityAfter, scopeBefore, scopeAfter,
                 observationWindow, catalogueRevision, sourceManifest,
                 safeFacts, collectionCoverage, conflicts, gaps)
DefaultEvidence = (kind, objectKey?, field, factClass, applicability,
                   valueOrState, evidenceRef, explicitness, confidence)
```

Implement this as a restricted profile of `device.observe`. No need for a device connection in an offline `VendorSource`. A customer with an approved archive can submit evidence using the same record shape. Its origin and confidence remain those of the archive.

1. Pin the device identity, incarnation, exact software and module context, source catalogue and allowed collections. Refuse an unavailable source explicitly. A restricted read cannot silently expand to fetching a full configuration.
2. Read each qualified source under its own bounds and grant. Record whether it describes shipped content, a product-reported default, a schema fallback, an inherited field or a configured value. Only a source qualified for the relevant class can establish it. Never derive factory values by voting across working devices.
3. Reread the identifying facts and continuity evidence. A replacement, restart with uncertain continuity, restore or upgrade during collection invalidates the combined result. If the source cannot prove a stable observation window, limit the promised consistency and block uses requiring more.
4. Project only approved typed facts. Retain redacted origin references, collection statuses, decoder and schema versions, applicable context, observation interval and digests of permitted projections. Exclude raw files, credentials, private keys, protected text, customer-specific values and secret-derived fingerprints from a reusable bundle. Keep device-specific comparisons under their original grant.
5. Separate confirmed reference facts from candidate facts needing review. If two qualified sources disagree on a field under the same applicability, return both origins and an unresolved conflict. A more specific context may explain the difference. Publish a qualified revision only for resolved facts and explicitly covered scopes. Preserve prior reviewed revisions.

### Equal values with different behaviour

Assume the fixture's approved build B supplies a profile with value 60 at a timeout field. Device A has a child that inherits 60. Device B explicitly sets 60 on its own child. Device C reports an effective 60 but its reader cannot tell whether it is explicit.

| Evidence | Display now | Preview when the parent becomes 90 |
|---|---|---|
| A, inheritance proved through the parent | 60, inherited, with the parent key | 90 if the same inheritance path remains valid |
| B, explicit assignment observed | 60, explicitly configured, equal to reference | 60 unless a reviewed edit removes the override |
| C, effective field only | 60, origin unknown | Unknown. Obtain a projection that preserves explicitness |
| D, inaccessible module | Unavailable with the module gap | Unknown. No absent-object or default claim |
| Two qualified reference sources give 60 and 75 for the same scope | Conflict with both source revisions | Hold affected calculations until applicability or precedence is established |

These are synthetic values. They demonstrate why an editor must expose “pin the current value”, “resume inheritance” and “use a documented reset” separately. A device may display the same number after each operation but behave differently on upgrade. Test two customised devices of one build against a common reference. Neither device's local differences should leak into the other comparison or the reusable bundle.

## Building and maintaining the reference

Follow the [shared catalogue](../shared-catalogue.md#sources) model for captured, reviewed and compiled facts. Reuse its kind IDs, version predicates, field types, links and origins. Add a versioned instance and inheritance index alongside it. Keep a single source for the meaning of a field. Each binding can independently implement the catalogue reader over the same immutable facts. A host can supply a [scoped inventory](inventory.md) for target comparison.

- Index immutable source manifests by product context, schema and capture scope. Retain the origin, verification method, coverage, extraction tool, digest and review state of each fact. Separate documented, captured, inferred and operator-annotated facts.
- Compare a clean baseline with the exact installed context. Record which members and modules were visible. Publishing a bundle requires complete declared coverage or explicit gaps. A hotfix or extension can change the applicable set.
- Keep approved public metadata and links separate from protected vendor content, customer captures and device secrets. Allow private reference bundles through the same provider interface. Do not embed secret material or assume redistribution rights for source manuals or factory artefacts.
- Promote a new immutable reference revision. Preserve prior references and consumed effective projections for review and recovery. The host can request impact analysis. A catalogue refresh never rewrites live configuration.
- In a large estate index by kind, canonical path, aliases, parent, capability, version interval and dependency. Cache reference answers by bundle and context. Scope live answers by principal, tenant, authority, target and observation revision. A picker must not disclose inaccessible names or counts.
- Require cases for missing kind, wrong build, unread module, alias ambiguity, mixed versions, inherited changes, local modification, opaque fields, duplicate names, catalogue downgrade, entitlement change and offline replay. Track kind coverage explicitly as the supported set grows.

F5's [local traffic profile reference](https://techdocs.f5.com/en-us/bigip-21-1-0/big-ip-local-traffic-management-profiles-reference/introduction-to-local-traffic-profiles.html) and [monitor reference](https://techdocs.f5.com/en-us/bigip-21-1-0/big-ip-local-traffic-manager-monitors-reference/monitors-concepts.html) illustrate why the catalogue must represent both preconfigured instances and the inheritance rules used when creating customer-specific objects.
