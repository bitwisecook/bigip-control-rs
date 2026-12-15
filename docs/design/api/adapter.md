# The appliance adaptor

[Public API conventions](README.md) · [Device contracts](../workspace.md#driver-and-transport-contracts) · [Packs](../application-schema.md#module-packs)

The `bigip-adapter` package exposes one bound `Appliance`. It is useful in a script, an inventory collector, a controller or a worker. It needs no deployment key, role, topology, release, queue or journal to read, compare and prepare a change. The caller supplies an authority identity and a reader. A convenience constructor in the facade assembles a reader from a connection profile and installed packs. An archive can use a caller-assigned offline authority with explicit provenance.

## One pool without an estate

Proposed Python surface, with a connection profile supplied by the host.

```python
with Appliance.open(profile, authority="east-a") as device:
    view = device.load("ltm/pool", name="/Payments/checkout")
    pool = view.ltm.pools["/Payments/checkout"]
    for member in pool.members.values():
        print(member.name, member.ratio)

    draft = view.draft()
    draft.edit(pool).members["web1:8443"].ratio = 5
    preview = device.prepare(draft)
    print(preview.changes, preview.blockers)
```

`load` performs one logical read and returns an immutable [view](../object-model.md). Looking up an object in it reports absent, incomplete and unsupported separately. Accessing a loaded member does no I/O. Ask for links with `follow`. A [draft](../object-model.md#changing-objects) remembers its baseline, touched paths and requested clears. `prepare` works from supplied observations and capability evidence. Missing inputs appear as requirements in the preview. It never writes or implicitly adopts. The same draft can become a [listed application component](../application-schema.md#fields-left-out) if the user later needs ownership and rollout management.

A generic client can use the same path for a kind unknown when it was compiled.

```rust
let key = device.key("ltm/pool", "/Payments/checkout")?;
let read = Read::new(key.clone()).select(["members", "monitor"])?;
let view = device.load(&call, [read]).await?;
let mut draft = view.draft();
draft.edit(view.get(&key)?)?.set_entry("members", "web1:8443", "ratio", 5)?;
let preview = device.prepare(&draft)?;
```

Both examples require a complete projection of the requested member. Member keys above are shorthand resolved within the pool's partition by the pack. Reject ambiguity. An archive and a live session expose the same read API. A difference in provenance or coverage stays visible even when values compare equal.

## Public surface

| Operation | Inputs → result | Behaviour |
|---|---|---|
| `open` / `from_reader` | Profile and authority, or bound reader and semantics registry → appliance | Verify live identity on open. A caller-owned reader stays open on detach. |
| `describe` | Kind, optional paths and operation → schema, semantics version, coverage and capabilities | Local lookup. Report unsupported and unknown separately. |
| `key` | Kind, full path, optional parent → key | Validate namespace, canonicalise aliases and preserve stable identity. |
| `observe` | Key, projection, facet and consistency requirement → observation | I/O. Default facet is running configuration. Returns evidence about one key, for a collector or auditor. Programs that follow links or make changes use `load`. |
| `observe_many` | Bounded list of uniquely tagged reads → tagged outcomes | I/O. Every tag gets a result or problem. Group compatible reads without promising an atomic snapshot. |
| `scan` | Scope, projection, filters, order, limit, cursor → page of observations | I/O. Expose which filters were evaluated locally. A keys-only projection supports discovery. |
| `load` / `extend` | Reads, requested links, depth and size budgets → immutable view. `extend` also takes an earlier view. | I/O. Batch, deduplicate by key and facet, detect cycles and retain every missing link reason. `extend` returns a new view and leaves the old one alone. |
| `compare` | Draft, or an observed value and a desired spec, plus a comparison policy → difference set | Pure. Classify drift, preserved values and unknowns by field. |
| `prepare` | Draft or difference set, optional additional evidence → change preview | Pure. Runs `compare` on a draft first. Return prerequisites, effects in a [safe order](../object-model.md#the-order-of-steps), protection, affected paths, inverse requirements and blockers. |
| `qualify` | Preview, current binding and operation scope → qualification | I/O. Recheck writer, permissions, support, baseline, inverse and expiry. Qualification has no write authority. |
| `close` | Drain deadline → closed or outstanding attempt IDs and diagnostics | Stop new calls, release owned sessions and leave caller-owned resources intact. |

A consumer can implement only `ObservationSource`, using `scan` with a single-key fallback or an explicit unsupported outcome. Batch reads have a bounded fallback over `observe`. Direct reads and previews require no executor. To submit a live edit, pass the preview to a host's checked single-authority execution path. It can use the local journal or supply its own durable execution ports. There is no implicit `save()` on an object. Apply, save to persistent configuration and activate traffic are separate decisions.

### A checked change without an estate

Bind an optional `ChangeExecutor` to the appliance client. The host supplies an ownership scope, policy, approvals and a durable store. A caller with only a reader can still hand off a preview to another process. The executor receives the same canonical change in either case.

```python
checked = executor.check(preview, scope)
if checked.ready:
    handle = executor.submit(checked.ref, approval, request_id)
    status = executor.status(handle)
```

| Operation | Contract |
|---|---|
| `check(preview, scope)` | Refresh dependencies and qualify the change and inverse. Return an immutable candidate reference, exact impact, digest and blockers. No effect. |
| `submit(ref, approval, requestId)` | Resolve the approved content, admit conditionally and return a durable handle. Reusing the request ID for different content conflicts. |
| `status(handle)` / `resume(handle, budget)` | Inspect the recorded outcome or progress bounded work using the [worker contract](runtime.md#worker-backend-operations). A timeout leaves the handle usable. |
| `restore(handle, approval)` | Recheck ownership and the verified effect before requesting a compensating operation with its own attempt identity. |

The local `bigip-execution` package wraps a single bounded change using `bigip-model` validation, a supplied ownership policy and the same durable admission and worker checks. It accepts only self-contained operations whose complete impact can be established within that scope. A host can supply these checks through an external executor. No application document, release strategy or fleet inventory is mandatory. Require enough evidence to establish the actual impact. If this edit also needs peer programming, traffic gates or broader consumer checks that the caller cannot supply, return those obligations as blockers. A single-device request cannot waive them.

### Canonical change example

Suppose a complete read of `/Payments/checkout` finds member `/Payments/web1:8443` with ratio 2, and the caller requests 5. This illustrative fragment is the portable difference handed to the caller. It contains no endpoint, command, credential or delivery setting.

```json
{
  "key": {"authority": "east-a", "kind": "ltm/pool", "name": "/Payments/checkout"},
  "facet": "running",
  "path": ["members", "/Payments/web1:8443", "ratio"],
  "before": {"state": "known", "origin": "explicit", "value": 2},
  "edit": {"op": "set", "value": 5},
  "classification": "managed_change",
  "baseline_ref": "observation-123"
}
```

This is one difference within a preview. The containing record pins the semantics version and evidence. A native binding might require a whole-pool write. In that case the requested path remains one ratio, the conflict footprint broadens to the pool and the [merge rules](../naming.md#shared-writes) apply. A source that proves the value but lacks an adequate revision can produce this difference while failing write qualification. A second read that finds an operator override must re-evaluate the field class and baseline before granting an effect.

## One meaning for each field

The model owns portable values and semantic interfaces. The pack supplies the rules. A native binding can parse a particular representation, but every source uses the same canonical comparison for a given semantics version.

```text
Observation = key, facet, presence, projected fields, edges, coverage, provenance
Presence    = Present | Absent(proof) | VersionedAbsent(epoch, proof) | Unknown(reason)
Field       = Known(value, origin) | ExplicitNull | Unset | Unread(reason) | Opaque(rawRef)
Origin      = Explicit | Default(defaultVersion) | Inherited(sourceKey, revision) | Calculated
Edit        = Keep | Set(value) | Clear | RemoveEntry(key)
Difference  = path, before, desired, classification, fieldClass, ruleId, evidenceRefs
Provenance  = source, authority, member, deviceIdentity, build, revision?, roleEpoch?,
              collectedAt, expiresAt, schemaVersion, semanticsVersion, warnings
```

`Unset` requires proof of omission under the source's schema. Omitted from a partial response means `Unread`. Preserve unknown text or protected bytes in `Opaque`. Values include exact numbers and units, open enums, addresses with route domain, endpoints with port or hostname, paths, ordered sequences, keyed maps, tagged alternatives and typed links. Plain address conversion can discard route domain or port only through an explicit projection. The wrappers return these as [native types](../native-types.md). A typed getter cannot silently coerce an unfamiliar value to zero. A secret carries a reference and proof of version or fingerprint, never its contents.

Compare declared configuration separately from effective values, operational state and persistence. Default and explicit zero may be equivalent for effective traffic while requiring different inverses. Preserve order only where significant. Keyed member order is immaterial unless the pack declares ordering. Keep link settings on the edge. A match on managed paths says nothing about unread paths. An unknown required value blocks destructive comparison and replacement.

| Replaceable pure operation | Contract |
|---|---|
| `ResourceSchema.validate(kind, version, projection, values)` | Typed values or path-specific diagnostics |
| `Normaliser.normalise(fields, context)` | Canonical fields, defaults, retained opaque data and missing inputs. Applying it twice is stable. |
| `ReferenceExtractor.edges(value, coverage)` | Typed links, possible references, provenance and unresolved sets |
| `ResourceComparator.diff(observation, intent, rules)` | Ordered differences, matched paths, preserved paths and unknowns |
| `ResourcePlanner.prepare(diff, evidence)` | Checked semantic operations, dependency and footprint requirements, exposure classification and inverse recipe |
| `ResourceVerifier.evaluate(expectation, observations, time)` | Verified, converging with next check, diverged or unknown, with reasons and evidence |

The default composition uses pack implementations. A customer can replace one operation by registering a compatible implementation ID and version. Include a replacement's semantics digest in expected projections, plans and audits. A version mismatch requires renormalisation from adequate evidence or a new read. Custom comparison cannot turn an unread value into absence, grant ownership or narrow a physical write footprint.

## Binding a driver

`bigip-device` owns native driver and carrier APIs. The binding in a module's worker feature pairs a typed codec with a compatible driver. `bigip-adapter` owns the public reader and binding interfaces. No public consumer above this boundary matches on REST, tmsh, SSH, HTTP statuses or native transaction types.

```text
Appliance → registry → ResourceBinding → typed driver → transport
                           ↓
                    decoded fields → pack semantics → Observation
```

| Boundary | Contract |
|---|---|
| `DriverFactory.open` | Profile, trust and session settings → bound session, verified identity, build, dialect and supported capability handles |
| `BindingFactory.bind` | Driver handle, pack, supported versions and authority constraints → resource binding or incompatibility |
| `ResourceCodec.request / decode` | Projection → typed native read, native reply → fields, missing paths, identity evidence and coverage. Internal to a binding. |
| `ResourceBinding.read / scan` | Canonical request → decoded record or page, with provenance and classified problems |
| `ResourceBinding.encode / qualify` | Semantic operation and fresh evidence → protected native operation, actual footprint, inverse capability, expiry and proof, or refusal |
| `ResourceExecutor.submit / inspect` | Admitted attempt and protected operation → receipt or delivery outcome. Attempt and receipt → effect evidence. |
| `ResourceBinding.readback` | Operation and evidence requirements → observations evaluated by the same verifier used for rehearsal |

A binding factory can be a typed constructor that captures its driver. Erase the type at the resource binding boundary. A new dialect supplies its own factory and codecs. Adding an SSH carrier for the same tmsh driver changes no pack semantics. A site with an existing canonical reader can implement `ObservationSource` directly. A custom mutation backend must separately meet the [execution contract](../execution-contracts.md#public-ports).

Register by kind or family, operation, facet, schema range, supported build, dialect and semantics version. Resolve in explicit profile order after intersecting capabilities. Reject ambiguous equal priorities and recursive dependencies. A fallback is eligible only with equivalent semantics, caller permission and a proved unsent operation. Never retry a possibly delivered mutation on another route. An alternative observation is separately attributed evidence.

## Native capabilities and ownership

Keep each capability independently discoverable. Profiling, connection sampling and native endpoint inspection are optional driver extensions. The ordinary reader need not define their methods.

| Port | Operations and result |
|---|---|
| `HttpExchange` | Send a prepared exchange once. Return status, repeated headers and a bounded byte stream. The REST driver owns paging, envelope errors and its own session refresh. |
| `SshSession` | Execute a prepared request with separate output streams, exit status and completion. A separate transfer capability reads a bounded artefact stream. |
| `TmshTransport` | Execute the same typed list request over SSH or an existing REST session. Require complete command and exit evidence. |
| `NativeReader` | Read one or enumerate a collection. Exactly one matching object for a successful present single read. Validate every key and collection boundary for a scan. |
| `Transaction` | Open, stage qualified operations, inspect, commit once or abort. Persist the transaction receipt before a commit that can take effect. |
| `TaskInspection` | Resolve a receipt to pending with next check, applied, rejected, aborted or unknown. Never infer rejection from a missing response. |
| `PolicyActivation` / `GroupOperation` | Apply a stored revision or perform a qualified group operation. Return observed active version or resulting membership and role evidence. |
| `Snapshot` / `Profiler` | Collect a scoped archive or bounded sample. Return source, interval, identity, coverage and a protected reference. Samples can feed a gate through an evidence provider. |

Pool connections by trusted endpoint, authority, identity, credential version and trust policy. Bound simultaneous exchanges, queued acquisition, idle lifetime and bytes. Serialise a session that cannot multiplex. On cancellation drain or discard an incomplete stream. Truncation invalidates coverage. Where native enumeration exceeds a bound, subdivide into provably covering scopes or report a gap. A cursor over cached partial output cannot certify a complete scan.

## Equivalence cases

Use the same checked fixtures for REST over HTTPS, tmsh over SSH, tmsh over REST and an archive wherever supported.

| Input | Required public result |
|---|---|
| A ratio expressed as text or an integer, members in a different order | Same canonical member ratio and no managed difference. Different provenance survives. |
| A monitor expression with a different required count | Semantic difference even when the monitor names match. |
| An omitted collection, explicit empty collection and inaccessible page | Three distinct observations. Only complete evidence can prove no members. |
| Same virtual name on two authorities or same address in two route domains | Distinct identities in the corresponding scope. |
| A multi-object tmsh response | Valid for a complete collection scan. Refuse it as a single-object result. |
| Unfamiliar property or missing write support | Round-trip or retain the unknown value. Preview reports the precise blocker. |
| One member edit on a shared pool | Direct preview, estate plan and audit agree on the path and values. Only authorised execution may change it. |
