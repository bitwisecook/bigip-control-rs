# Domain records for reusable providers

[Customer interfaces](provider-api.md) · [Envelopes and operations](interfaces.md) · [Implementations](library.md)

These are proposed minimum domain fields for the common interfaces. They sit inside the question, answer, effect and receipt envelopes. A scope, deadline, source revision, error or evidence requirement already present there need not be duplicated in the argument. Each operation takes one typed argument and returns one typed result.

`?` marks an optional field. `[T]` is an ordered list, `Set<T>` an unordered collection and `Ref<T>` a checked immutable reference. IDs, selectors, units, instants, addresses and handles have distinct types. Missing means unspecified, never a successful negative answer. Where two records refer to one another, use keys and versioned references.

## Inventory, service and address discovery

```text
InventoryQuery<S> = (snapshot, itemKind, selector: S, projection, order, cursor?)
Site = (id, incarnation, displayName, region?, failureDomains, labels, sourceRefs)
Device = (id, incarnation, siteId, family, managementRef, identityProofRef?,
          capabilities, attachmentIds, labels, sourceRefs)
Space = (id, administrativeDomain, mappedExternalSpaces, connectivityPolicy)
Attachment = (id, deviceId, siteId, spaceId, role, segmentId, interfaceKey,
              addresses, allowedUses, observedState?)
Relation = (sourceKey, relationKind, targetKey, validScope, attributes)
EndpointQuery<S> = (selector: S, scope, family, transport, portPolicy,
                    allowedSpaces, readinessPolicy, expectedCardinality)
PortPolicy = Fixed(port) | Named(name) | SourceProvided(allowedRange)
Cardinality = ExactlyOne | Range(min, max?) | Many
EndpointSet = (members, exclusions)
EndpointResult = Reading<EndpointSet>
```

An inventory provider can implement one item kind. Supply `query<Site>` for a customer site table. Supply related item kinds only where consumers require them. An attachment has a role such as `handoff` independent of its vendor-specific interface key. A topology edge is evidence with a scope. A site label does not prove a route.

Typical selector payloads follow. Account, view or cluster fields can be fixed in a binding. The effective question records the resulting scope. Keep source-specific selectors out of the endpoint result.

| Selector type | Required discriminators | Explicit choices |
|---|---|---|
| Service key | Directory namespace and stable service key | Desired revision or allowed freshness |
| Literal | Typed endpoints and network space | Address family and port source |
| DNS | Absolute owner, type and view | Vantage, alias budget and target-port rule |
| EC2 | Account, region, VPC and one of instance ID, exact name or tag predicate | State filter, NIC, primary or secondary, public or private, single or set |
| AWS target group | Account, region, group ARN, target type and permitted address space | Port interpretation, readiness, drain, zone and instance-address resolution |
| NetBox | Instance, tenant, site, service or device key, VRF or global | Address bindings, explicit interface and allowed fallback |
| Consul | Instance, datacentre, scoped namespace and service | Tags, passing policy, service or node address and port |
| Kubernetes | Cluster, namespace, service identity, port and family | Accepted controllers, condition policy and zone preference |
| Step outputs | Producer selection, epoch, site, audience and service | Required facets, port, minimum and distinctness |

A reader returns observations. A policy function turns the observations into admissible candidates. A verifier establishes readiness for a particular path. These responsibilities remain separate even when one client can supply all three.

## Identity and resource allocation

```text
Subject = Root(SubjectKey) | Child(ChildKey)
IdentityQuery = BySubject(Subject) | ById(CanonicalId) | ByAlias(Alias)
Identity = (subject, canonicalId, owner, state, generation, parentId?, sourceRef)
EnsureId = (subject, issuer, namespace, requestedValue?, formatRule?, parentProof?)
AliasChange = (alias, relation, canonicalId, previousLink?, ownershipProof)
CapacityNeed<U> = (slot, unit, quantity, eligiblePools, constraints, disposition)
Availability<U> = (pool, accountingDomain, unit, freeBound, exclusions,
                   outstandingClaims, sampleRef, candidates?)
FreeBound = Exact(count) | AtLeast(count) | Unknown(reason)
Allocation<U> = (slot, allocationRef, owner, value: U, units, epoch,
                 state, expiresAt?, renewalPolicy?, rights, evidenceRef)
HoldSpec<U> = (proposal, owner, requestedDuration?, expectedSlotGeneration)
Renew = (allocationRef, expectedEpoch, requestedExpiry, continuingUseProof)
Commit = (allocationRef, expectedEpoch, ownerBindingRef, consumerRefs)
Release = (allocationRef, expectedEpoch, retirementProof, retentionCheck)
```

`capacity.ensure` consumes the slot, admitted operation and `HoldSpec<U>`. A confirmed `Held<U>` references the resulting `Allocation<U>`. A reservation is an outcome of that call. Its optional commit and release advance the same record. `U` can represent an address in a particular space, a quantity of licensed capacity or another bounded resource. Address proposals include family, allowed prefixes, conflict domain and excluded values. A lower bound of zero conveys no proof of exhaustion. Identity issuance may consume a permanent identifier even on failure. Use a distinct issuer contract rather than assuming it supports release.

For an exact typed ID key and the binding/index constraints see [identity](identity.md). For reservation state and correlation rules see [capacity](reservations.md).

## DNS, certificate and trust

```text
Resolve = (name, rrType, view, vantage, family?, aliasLimit)
RRKey = (authority, zone, view, ownerName, rrType)
RRSet = (key, values: Set<RData>, ttlSeconds, revision, ownerEvidence?)
RRChange = (key, ownedSubset, add, remove, desiredTtl?, prerequisites)
CertificateQuery = ByPin(pin) | ForUse(subject, names, use, issuerPolicy)
CertificateDescriptor = (versionRef, issuer, serial, names, permittedUses,
                         validFrom, validUntil, publicFingerprint,
                         chainRef, keyHandle, custodyScope, status)
KeyRequest = (subject, algorithmPolicy, usage, exportPolicy, permittedTargets)
KeyResult = (keyHandle, publicIdentity, csrRef?, attestationRef?)
Order = (subject, issuerProfile, names, csrRef, keyHandle, use,
         validityPolicy, validationPolicy, previousVersion?)
OrderStatus = Pending(orderRef, requirements, inspectAfter?)
            | Issued(orderRef, certificateRef) | Rejected(reason)
Challenge = (orderRef, authorisationRef, method, target, proofRef, expiresAt)
Finalise = (orderRef, csrRef, authorisationProofs)
Revoke = (certificateRef, issuer, reason, authorityProof)
```

A record update can own an entire RRset or a subset under explicit sharing. A challenge writer changes only its own values. For a CA without an online challenge step the pending result may require an externally supplied approval. A completed issue does not establish installation, active selection or trust by clients. Verify those in the device and path domains.

## Content, secrets, time and evidence

```text
ContentDescriptor = (pin, owner, mediaType, digest, length, sensitivity, dependencies)
SecretDescriptor = (opaqueRef, version, purpose, permittedRecipients, expiresAt?)
SecretUse = (descriptorRef, permittedOperation, recipient, localDeliveryMethod)
LeaseRequest = (purpose, scope, recipient, duration, renewalPolicy)
TimeSample = (source, observedUtc, uncertainty, quality, validity)
Expectation = (subject, scope, facet, predicate, vantage, maxAge, minimumCoverage)
ProbeRequest = (expectation, flow?, serviceIdentity?, credentialUse?, limits)
Proof = (expectationRef, outcome, observations, subjectIncarnation,
         authorityEpoch?, producer, validity)
ProjectionChange = (target, ownedPaths, predecessor, desiredRef,
                    originOperation, mappingVersion, dependencyProofs)
```

A protected stream or process-local credential handle cannot be placed in a serialised output. Persist an authorised descriptor reference and its version. A fixture clock and synthetic proof must carry their provenance. A live admission policy cannot accept them as real observations.

## Variability without a new core release

A provider may add optional vendor evidence in its own namespace. A consumer that depends on a vendor field declares that schema and the new required semantics. Never treat an unknown extension as a successful safety check. An opaque selector can be supported by a provider accepting that selector type and returning the standard value. A genuinely new value type requires a registered schema and explicit projection into a known input, or a new consumer that understands it.
