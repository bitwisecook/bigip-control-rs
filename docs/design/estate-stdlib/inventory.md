# Inventory sources, captures and evidence

[Design index](README.md) · [Inventory requests](records.md) · [Vendor catalogue](vendor-catalogue.md) · [Admission](planning.md)

A small estate can pass a list of devices. A larger one can expose a regional index, a recent read from an appliance or a historical capture. A planner must be able to ask **what is known about this exact thing, as of when, in which view, and what can that answer prove?** The same interface should support an inventory browser, historical comparison, finding candidate dependencies and supplying fresh facts to a plan.

## Keep the views distinct

| View | Can establish within its scope | Additional evidence needed |
|---|---|---|
| Declared estate or source registry | Intended membership, constraints, labels and mappings under that source's authority | Actual device identity, configuration, health and routing |
| Clean reference | What an approved vendor bundle says about a release | Applicability and observed object on each target |
| Archive index | Which entries an authorised capture contains, with origin, sizes and extraction status | Successful decoding to claim anything about contained configuration |
| Captured running or saved configuration | What a particular member recorded during a known interval, for the successfully parsed subset | Coverage of other members, later changes and current state |
| Direct running or saved read | Observed values and metadata on the verified member at read time | Sufficient freshness, peer evidence and equivalence for each proposed operation |
| Runtime or probe | Evidence of service, health or reachability at a named vantage | Configuration ownership, persistence and other paths |

An archive entry named like a configuration file may contain only a fragment or an error. A complete directory of archive entries does not imply a complete configuration graph. A current running read cannot answer what will persist through restart. Store running and saved readings side by side. Present conflicts with both sources, times and member identities. Never pick the newest value simply because the index was rebuilt recently.

## Record and access contracts

```text
Origin = (sourceId, sourceIncarnation, acquisitionId, originKind,
          memberId?, authority?, product?, build?, captureInterval,
          sourceRevision?, contentDigest?, decoderId?, decoderVersion?)
Snapshot = (id, generation, visibleScope, origins, observationWindow,
            publicationRevision, schemaVersion, coverageRefs, expiresAt?)
Domain = (itemKind, view, member?, authority?, partition?, parent?,
          selector, requestedFacets, visibilityScope)
Coverage = (domain, coveredPredicate, coveredFacets, consistency,
            complete, exclusions, failedRanges, limitsHit, asOf)
Row<T> = (qualifiedKey, value: T, originRef, rowRevision, observedAt,
          fieldEvidence, unavailableFields, edges, evidenceRef?)
Manifest = (snapshot, orderedPartitionRefs, rowCounts, contentDigests,
            sourceRefs, coverageRefs, producerIdentity, generation)
```

An archive row key includes source incarnation, acquisition, member and an unambiguous entry ID within that capture. Retain the source path for display. Repeated paths need separate IDs. A device object key includes the actual authority or member scope, view, kind, partition, folder, parent and native ID. Joining across views needs an explicit identity relation. A device replaced under the same hostname starts a different incarnation. Archive member here can also mean a file in a capture. Use different types for physical device IDs and file entry IDs.

| Operation | Input | Result and checks |
|---|---|---|
| `snapshot` | Source, authorised scope, required view, age, optional exact revision | A pin and coverage descriptors. No silent substitution of a different view |
| `coverage` | Pin, domain, minimum consistency and facets | Covered subset and reasons for gaps, including unparsed data, omitted fields and inaccessible ranges |
| `query` | Pin, typed selector, projection, order, page limits and optional cursor | Stable page, continuation and coverage. Include a unique tie breaker in the order |
| `get` | Pin, qualified key and projection | Exact row, proven absence for the key or a scoped gap. Same authorisation as a list |
| `edges` | Pin, start key, relation types, direction and traversal budget | Nodes, attributed edges and frontier gaps. A missing reverse index cannot prove no other users |
| `changes_since` | Old pin, requested end revision, scope and projection | Ordered additions, changes, proved removals or a gap requiring a new snapshot |
| `affected` | Changed keys, domains and dependency index revision | Candidate roots, invalidated predicates, remaining unknown domains and safe rescan scope |

An embedded provider can implement these from an immutable map. A remote provider can use the host's authenticated transport. A host may materialise a small exact-key index from a complete result. Declare the supported methods so a client can refuse an unbounded full scan. Standard library readers cover supplied snapshots and a paged, grant-scoped host source. Archive collection, parsing, storage, subscriptions and expiry scheduling are host services.

### Coherence and publication

A local immutable snapshot needs one checked construction. For a distributed host use the following optional producer contract. The guarantees apply equally to a database transaction or to a manifest referencing immutable objects.

1. Acquire a fenced generation for the exact source and publication scope. Record the expected current head, capture digest, grant, decoder version and cancellation boundary. An acquisition in progress is invisible to readers.
2. `stage(generation, partitionKey, digest, rows, coverage)` writes only to that generation. Repeated identical batches coalesce. A different digest for the same key conflicts. Validate data limits, keys and origin. Retain failed ranges explicitly.
3. Build the manifest and verify every referenced part is readable and matches its count and digest. Verify all rows satisfy the declared scope, the key index agrees with the paged listing and the coverage actually follows from the captured inputs. A corrupt part blocks publication. A deliberately partial result can be published as a separate incomplete view.
4. `publish(generation, manifest, expectedHead, fence)` atomically exposes pages, point lookups and coverage through a single visibility record. Check producer authority at commit. A later worker cannot publish an earlier worker's unfinished set. Keep the last complete view available with its original time if refresh fails.
5. On uncertain publication inspect the operation and the committed manifest. A valid duplicate returns the same pin. Stale fences and conflicting manifests never win. `discard(generation, expectedState)` can only clear unreferenced staging data. Retain committed pins for active readers, accepted evidence, audits and recovery according to owner policy.

A read pin never moves. Page cursors bind the pin, authenticated visibility, canonical predicate, projection, order and last key. Recheck access on each page and point read. A changed grant or expired cursor ends the scan. Restart under a new pin. Do not mix pages or infer deletion from a truncated response. Counts, facets and existence checks obey the same scope as rows. Resolve deep links by identity under a fresh grant. A link, local path or cursor is never a credential.

A browser can request the metadata for one entry without fetching an entire QKView. Opening content requires a separately allowed `artefacts.open` for the exact pin and entry, with byte, decompression, media and redaction controls. Deliver only the permitted projection. Keep raw material out of ordinary evidence, logs and plans. The transport can close when a view closes. No background stream is required by these interfaces.

### Incremental refresh and use in plans

Map the current [projected inventory sets](../../../crates/adaptor/src/inventory/refresh.rs) into source observations. Preserve the member identity, per-collection time, projection, field evidence and revision. A host invalidation signal selects the next bounded refresh. If an object may have moved, refresh both the old and new domains together. An unchanged partition retains its old observation time. A gap in a change sequence invalidates the domains that could have changed, including negative answers and selector results. A new endpoint can match a selector even when its ID was absent from the previous result.

For each required fact compute the intersection of requested scope, authorised scope, source authority, proven coverage and admissible observation window. A complete small subset can authorise an exact read inside it. It cannot establish a collection-wide invariant. Preserve the revision vector when combining providers with no shared transaction. A host can supply a bounded skew policy. If the operation requires a stronger guarantee, require re-observation, a conditional write or a narrower proposal.

## Worked case

An engineer asks why Shop's HTTP profile behaves differently at West.

1. The picker reads reference bundle B for West's exact build. It shows the expected parent and inherited settings. A capture index has two configuration entries from member W1. Viewing the entries proves only that both were captured.
2. The decoded running view contains the child and its parent. The saved view has an older child. W2 has no capture. Report the effective running fields for W1 at capture time, the saved difference and unknown peer coverage. Link to evidence by opaque ID. A separately authorised reviewer can request the underlying content.
3. The owner asks to release a new shared revision. The planner requests fresh W1 and W2 reads of the precise child, parent and dependent relationships, plus authority, convergence and save evidence. The captured rows remain useful for explanation. They do not satisfy these current checks.
4. A scoped live read finds a conflicting parent on W2. Keep the last complete inventory for historical comparison, mark the new conflict, and block that shared installation and dependent activation. A separate unaffected site can progress only if the release policy allows it.
5. After correction a new generation satisfies the exact obligations. The approval identifies the new observations and material projection. Replaying the historical explanation continues to select the original pin.

Test this with a one-file provider and two independent remote readers. Interleave a cancelled writer, stale publisher, duplicate commit, failed point index, repeated file path, expired page, cross-device lookup, filtered empty result, changed grants and a decoder upgrade. Check that offline browsing, historical comparison and qualification for change give distinct, explainable answers.

## Scoped views and links

Use the same qualified identities for investigation, editing, deployment review and audit. A view is an authorised projection of evidence. A row is useful even when there is no managed deployment. Preserve contrary evidence and a reason for every unresolved relationship.

```text
ViewRequest = (principal, purpose, permittedScope, viewKind, selector,
               projection, snapshotPin?, order, limit, cursor?)
ViewStart = (viewId, scopeDigest, accessEpoch, snapshotPin, replayPosition,
             rows, coverage, cursor?, expiry)
RowLink = (resourceType, qualifiedIdentity, incarnation, facet,
           revisionOrSnapshot?, relation?, evidenceRef?)
ViewDelta = (viewId, accessEpoch, predecessor, position,
             affectedKeys, changes, coverage, invalidations)
```

1. **Constrain before computing.** Resolve tenant, object and field visibility inside the source query. Apply those constraints before joins, ranking, counts, facets, reverse-edge expansion, search suggestions or materialisation. Authorise both ends of a disclosed edge. Never obtain a global total and subtract hidden rows for display. Partition caches by effective visibility and policy epoch.
2. **Link by identity.** Allow navigation from a native object to its physical incarnation, authority, estate revision, possible workload, deployment receipt and exact shared projection when authorised. A copied link carries no bearer grant. Resolve the requested facet under a fresh access check on every open. A replacement using the same display name never becomes the destination of a historical link.
3. **Start a consistent view.** The host returns a pinned result and a replay position from one consistent cut, or a gap requiring a restart. Read subsequent pages against that cut. If supporting live updates, buffer authorised changes after the cut and apply them in order. Discard exact duplicates. A gap requires an explicitly bounded rescan. Revalidate each subscription on open, resume, delivery and grant change.
4. **Invalidate both halves.** On an access change invalidate the snapshot, pagination and replay position together. Stop delivery, drop queued data for the former view, evict inaccessible local rows and obtain a new scoped view. On reconnect verify the cursor and authenticated principal before resuming. No stream processing runs inside the SDK between invocations.
5. **Keep safety and disclosure independent.** A delegated worker can evaluate a wider precondition under its own grant. Return a scoped verdict with an opaque proof reference and a safe reason. If another tenant consumes the same resource, an operator might see only “shared precondition unsatisfied”. No hidden identity, count, ranking change or privileged row is returned. A caller's filtered graph can never prove a resource unused.

Show planned placement, recorded deployment, current running configuration, saved configuration and independently observed service as separate facets. For a hand-managed pair an external metadata reader might associate a virtual with Shop while a name recogniser suggests a different workload. Present the dated results, matching method, strength and disagreement. Support investigation without an ownership claim. Require explicit reconciliation and adoption before management.

A dashboard can receive every permitted health sample. Only a change to an actual dependency, predicate or material selection enters the [input vector](admission.md#scoped-input-vector). Preserve invalidation of negative queries and predicate matches. An added backend can be relevant even though it has no existing graph edge.
