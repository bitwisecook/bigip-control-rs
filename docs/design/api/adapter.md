# The appliance adaptor

This page is part of the [design](../workspace.md). The [language manuals](../../../bindings/README.md) describe the functions that are available.

[Public API conventions](README.md) · [Device contracts](../workspace.md#driver-and-transport-contracts) · [Packs](../application-schema.md#module-packs)

The `bigip-adapter` package has one bound `Appliance`. You can use it in a script, an inventory collector, a controller or a worker. It can read, compare and prepare a change without a deployment key, role, topology, release, queue or journal.

The caller supplies an authority identity and a reader. A convenience constructor in the facade makes a reader from a connection profile and the installed packs. An archive can use an offline authority that the caller assigns. The provenance must then be explicit.

## One pool without an estate

In this Python example, the host supplies the connection profile.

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

`load` does one logical read and returns an immutable [view](../object-model.md). When you look up an object in the view, the result shows absent, incomplete and unsupported separately. Access to a loaded member does no I/O. To get links, call `follow`.

A [draft](../object-model.md#changes-to-objects) records its baseline, the paths that you touched and the clears that you requested. `prepare` uses the supplied observations and the evidence of capabilities. If an input is missing, the preview shows it as a requirement. `prepare` never writes, and it never adopts an object implicitly. If you want ownership and rollout management later, the same draft can become a [listed application component](../application-schema.md#fields-left-out).

A generic client can do the same for a kind that was unknown when you compiled the client.

```rust
let key = device.key("ltm/pool", "/Payments/checkout")?;
let read = Read::new(key.clone()).select(["members", "monitor"])?;
let view = device.load(&call, [read]).await?;
let mut draft = view.draft();
draft.edit(view.get(&key)?)?.set_entry("members", "web1:8443", "ratio", 5)?;
let preview = device.prepare(&draft)?;
```

The two examples must have a complete projection of the requested member. The member keys in the examples are short forms. The pack resolves them in the partition of the pool, and an ambiguous key is rejected.

An archive and a live session have the same read API. A difference in provenance or coverage stays visible, even when the values are equal.

## Public operations

| Operation | Inputs → result | Behaviour |
|---|---|---|
| `open` / `from_reader` | Profile and authority, or bound reader and semantics registry → appliance | `open` makes sure that the live identity is correct. A reader that the caller owns stays open after a detach. |
| `describe` | Kind, optional paths and operation → schema, semantics version, coverage and capabilities | Local lookup. Reports unsupported and unknown separately. |
| `key` | Kind, full path, optional parent → key | Validates the namespace, makes aliases canonical and keeps a stable identity. |
| `observe` | Key, projection, facet and consistency requirement → observation | I/O. The default facet is the running configuration. Returns evidence for one key, for a collector or an auditor. A program that follows links or makes changes uses `load`. |
| `observe_many` | Bounded list of reads, each with a unique tag → tagged outcomes | I/O. Each tag gets a result or a problem. Compatible reads can be grouped, but the operation does not promise an atomic snapshot. |
| `scan` | Scope, projection, filters, order, limit, cursor → page of observations | I/O. Shows which filters were evaluated locally. To discover objects, use a projection of keys only. |
| `load` / `extend` | Reads, requested links, budgets for depth and size → immutable view. `extend` also takes an earlier view. | I/O. Reads in batches, removes duplicates by key and facet, and finds cycles. Keeps the reason for each missing link. `extend` returns a new view and does not change the earlier view. |
| `compare` | Draft, or an observed value and a desired specification, plus a comparison policy → difference set | Pure. Classifies drift, kept values and unknown values by field. |
| `prepare` | Draft or difference set, optional other evidence → change preview | Pure. Runs `compare` on a draft first. Returns the prerequisites, the effects in a [safe order](../object-model.md#the-order-of-steps) and the protection. Also returns the affected paths, the requirements of the inverse and the blockers. |
| `qualify` | Preview, current binding and operation scope → qualification | I/O. Examines the writer, permissions, support, baseline, inverse and expiry again. A qualification gives no authority to write. |
| `close` | Drain deadline → closed, or outstanding attempt IDs and diagnostics | Stops new calls and releases the sessions that the appliance owns. Does not change resources that the caller owns. |

A customer can implement only `ObservationSource`. Its `scan` can read a single key instead, or it can return an explicit unsupported outcome. A batch read can use a bounded number of `observe` calls instead. Direct reads and previews do not use an executor.

To submit a live edit, give the preview to the execution path of a host. That path does the checks and changes one authority. It can use the local journal, or the host can supply its own durable execution ports. An object has no implicit `save()`. These are three separate decisions:

- apply the change
- save it to the persistent configuration
- activate the traffic.

### A checked change without an estate

You can bind an optional `ChangeExecutor` to the appliance client. The host supplies an ownership scope, a policy, approvals and a durable store. A caller that has only a reader can give a preview to another process. In the two cases, the executor receives the same canonical change.

```python
checked = executor.check(preview, scope)
if checked.ready:
    handle = executor.submit(checked.ref, approval, request_id)
    status = executor.status(handle)
```

| Operation | Contract |
|---|---|
| `check(preview, scope)` | Refresh the dependencies, and qualify the change and its inverse. Return an immutable candidate reference, the exact impact, the digest and the blockers. No effect. |
| `submit(ref, approval, requestId)` | Resolve the approved content, admit it conditionally and return a durable handle. If a request ID is used again for different content, that is a conflict. |
| `status(handle)` / `resume(handle, budget)` | Inspect the recorded outcome, or continue bounded work with the [worker contract](runtime.md#worker-backend-operations). After a timeout, you can still use the handle. |
| `restore(handle, approval)` | Examine the ownership and the verified effect again. Then request a compensation operation that has its own attempt identity. |

The local `bigip-execution` package wraps one bounded change. It uses these parts:

- the validation in `bigip-model`
- an ownership policy that the host supplies
- the same durable checks for admission and for workers.

The package accepts only self-contained operations. It must be able to establish the complete impact of an operation in that scope. A host can supply these checks through an external executor. An application document, a release strategy and a fleet inventory are not mandatory.

The evidence must be sufficient to establish the actual impact. An edit can also depend on these items:

- programming of a peer
- traffic gates
- broader checks of consumers.

If the caller cannot supply them, return those obligations as blockers. A request for a single device cannot waive them.

### Canonical change example

In this example, a complete read of `/Payments/checkout` finds member `/Payments/web1:8443` with ratio 2. The caller requests ratio 5. This fragment is the portable difference that the caller receives. It contains no endpoint, command, credential or delivery setting.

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

This is one difference in a preview. The record that contains it pins the semantics version and the evidence.

A native binding can make a write of the whole pool necessary. Then the requested path stays one ratio, but the conflict footprint becomes the whole pool. The [merge rules](../naming.md#shared-writes) apply.

A source can prove the value but not have an adequate revision. That source can produce this difference, but the write does not qualify. A second read can find that an operator changed the value. Before you grant an effect, evaluate the field class and the baseline again.

## One meaning for each field

The model owns the portable values and the semantic interfaces. The pack supplies the rules. A native binding can parse its own representation. But for one semantics version, every source uses the same canonical comparison.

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

`Unset` must have proof that the field was omitted under the schema of the source. If a field is omitted from a partial response, it is `Unread`. Keep unknown text or protected bytes in `Opaque`.

A value can be one of these types:

- an exact number and its unit
- an open enum
- an address with a route domain
- an endpoint with a port or a host name
- a path
- an ordered sequence or a keyed map
- a tagged alternative
- a typed link.

A conversion to a plain address can discard the route domain or the port only through an explicit projection. The bindings return these values as [native types](../native-types.md). A typed getter cannot silently change an unfamiliar value to zero. A secret carries a reference and a proof of its version or fingerprint. It never carries its contents.

These rules apply to a comparison:

- Compare the declared configuration separately from the effective values, the operational state and the persistence.
- A default and an explicit zero can be equivalent for effective traffic. They can have different inverses.
- Keep the order only where it is significant. The order of keyed members is not significant unless the pack declares an order.
- Keep the settings of a link on the edge.
- A match on the managed paths gives no information on the paths that were not read.
- If a required value is unknown, block a destructive comparison and a replacement.

| Replaceable pure operation | Contract |
|---|---|
| `ResourceSchema.validate(kind, version, projection, values)` | Typed values, or diagnostics for each path |
| `Normaliser.normalise(fields, context)` | Canonical fields, defaults, opaque data that it kept and missing inputs. A second application gives the same result. |
| `ReferenceExtractor.edges(value, coverage)` | Typed links, possible references, provenance and unresolved sets |
| `ResourceComparator.diff(observation, intent, rules)` | Ordered differences, matched paths, kept paths and unknowns |
| `ResourcePlanner.prepare(diff, evidence)` | Checked semantic operations, requirements for dependencies and footprint, class of exposure and inverse recipe |
| `ResourceVerifier.evaluate(expectation, observations, time)` | Verified, converging with the time of the next check, diverged or unknown. Includes reasons and evidence. |

The default composition uses the implementations in the pack. To replace one operation, a customer registers a compatible implementation ID and version. Include the semantics digest of the replacement in expected projections, plans and audits. If the versions do not match, normalise again from adequate evidence, or do a new read.

A custom comparison cannot do these actions:

- change an unread value into absence
- grant ownership
- make a physical write footprint narrower.

## How to bind a driver

`bigip-device` owns the native APIs of drivers and carriers. The binding is in the worker feature of a module. It pairs a typed codec with a compatible driver. `bigip-adapter` owns the public interfaces for readers and bindings. Above this boundary, no public consumer matches on REST, tmsh, SSH, HTTP statuses or native transaction types.

```text
Appliance → registry → ResourceBinding → typed driver → transport
                           ↓
                    decoded fields → pack semantics → Observation
```

| Boundary | Contract |
|---|---|
| `DriverFactory.open` | Profile, trust and session settings → bound session, verified identity, build, dialect and handles for the supported capabilities |
| `BindingFactory.bind` | Driver handle, pack, supported versions and authority constraints → resource binding or incompatibility |
| `ResourceCodec.request / decode` | Projection → typed native read. Native reply → fields, missing paths, identity evidence and coverage. Internal to a binding. |
| `ResourceBinding.read / scan` | Canonical request → decoded record or page, with provenance and classified problems |
| `ResourceBinding.encode / qualify` | Semantic operation and fresh evidence → protected native operation, actual footprint, inverse capability, expiry and proof, or refusal |
| `ResourceExecutor.submit / inspect` | Admitted attempt and protected operation → receipt or delivery outcome. Attempt and receipt → effect evidence. |
| `ResourceBinding.readback` | Operation and evidence requirements → observations. The verifier that evaluates them is the same one that a rehearsal uses. |

A binding factory can be a typed constructor that captures its driver. Erase the type at the boundary of the resource binding.

- A new dialect supplies its own factory and codecs.
- An SSH carrier for the same tmsh driver changes no pack semantics.
- A site that has a canonical reader can implement `ObservationSource` directly.
- A custom backend for writes must separately obey the [execution contract](../execution-contracts.md#public-ports).

Register a binding by kind or family, operation, facet, schema range, supported build, dialect and semantics version. Intersect the capabilities, then resolve the binding in the explicit order of the profile. Reject equal priorities that are ambiguous, and reject recursive dependencies.

An alternative binding is eligible only if all these conditions are true:

- The semantics are equivalent.
- The caller has permission.
- There is proof that the operation was not sent.

If a write was possibly delivered, never retry it on another route. An alternative observation is separate evidence with its own source.

## Native capabilities and ownership

A program can discover each capability independently. Profiling, connection samples and the inspection of native endpoints are optional extensions of a driver. An ordinary reader does not have to define their methods.

| Port | Operations and result |
|---|---|
| `HttpExchange` | Send a prepared exchange one time. Return the status, the repeated headers and a bounded byte stream. The REST driver owns the pages, the envelope errors and the refresh of its own session. |
| `SshSession` | Run a prepared request with separate output streams, an exit status and completion. A separate transfer capability reads a bounded artefact stream. |
| `TmshTransport` | Run the same typed list request through SSH or an existing REST session. The evidence of the command and of its exit must be complete. |
| `NativeReader` | Read one object or enumerate a collection. A successful single read of a present object has exactly one match. In a scan, validate every key and the boundary of the collection. |
| `Transaction` | Open, stage qualified operations, inspect, commit one time or abort. Save the transaction receipt before a commit that can have an effect. A [virtual transaction](../layers.md#virtual-transactions) uses this port for its switch, and stages the rest before it. |
| `TaskInspection` | Resolve a receipt to pending with the time of the next check, applied, rejected, aborted or unknown. A missing response never proves rejection. |
| `PolicyActivation` / `GroupOperation` | Apply a stored revision, or do a qualified group operation. Return the active version that was observed, or evidence of the new membership and role. |
| `Snapshot` / `Profiler` | Collect a scoped archive or a bounded sample. Return the source, interval, identity, coverage and a protected reference. Samples can supply a gate through an evidence provider. |

Pool connections by trusted endpoint, authority, identity, credential version and trust policy. Set a limit for each of these items:

- simultaneous exchanges
- the queue for a connection
- the lifetime of an idle connection
- bytes.

If a session cannot multiplex, send one exchange at a time. When an exchange is cancelled, drain or discard its incomplete stream. Truncation makes the coverage invalid.

A native enumeration can exceed a limit. If that occurs, divide it into scopes that provably cover it, or report a gap. A cursor over cached partial output cannot certify a complete scan.

## Equivalence cases

These sources give the same public result wherever they support the input: REST over HTTPS, tmsh over SSH, tmsh over REST, and an archive.

| Input | Required public result |
|---|---|
| A ratio expressed as text or an integer, members in a different order | The same canonical member ratio and no managed difference. The different provenance stays visible. |
| A monitor expression with a different required count | A semantic difference, even when the monitor names match. |
| An omitted collection, an explicit empty collection and an inaccessible page | Three distinct observations. Only complete evidence can prove that there are no members. |
| The same virtual name on two authorities, or the same address in two route domains | Distinct identities in the corresponding scope. |
| A tmsh response with many objects | Valid for a complete collection scan. Refused as the result of a single read. |
| An unfamiliar property, or no support for a write | The unknown value is kept or makes a round trip. The preview reports the exact blocker. |
| An edit of one member on a shared pool | The direct preview, the estate plan and the audit agree on the path and the values. Only authorised execution can change it. |
