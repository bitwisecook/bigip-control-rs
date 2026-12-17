# The appliance adaptor

This page is part of the [design](../workspace.md). The [language manuals](../../../bindings/README.md) describe the functions that are available.

[Public API conventions](README.md) · [Device contracts](../workspace.md#driver-and-transport-contracts) · [Packs](../application-schema.md#module-packs)

The `bigip-adaptor` package has one bound `Appliance` for each device. In the facade and the bindings, an `Adaptor` holds the sessions and the journal of a program and gives an `Appliance` for each device: `adaptor.load(device, …)` and `device.load(…)` are one call. A transaction needs the journal, so it is `adaptor.transaction(device)`. You can use it in a script, an inventory collector, a controller or a worker. It can read, compare and preview a change without a deployment key, role, topology, release, queue or journal.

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
    preview = device.preview(draft)
    print(preview.changes, preview.blockers)
```

`load` does one logical read and returns an immutable [view](../object-model.md). When you look up an object in the view, the result shows absent, incomplete and unsupported separately. Access to a loaded member does no I/O. To get links, call `follow`.

A [draft](../object-model.md#changes-to-objects) records its baseline, the paths that you touched and the clears that you requested. `preview` uses the supplied observations and the evidence of capabilities. If an input is missing, the preview shows it as a requirement. `preview` never reads or writes the device, and it never adopts an object implicitly. If you want ownership and rollout management later, the same draft can become a [listed application component](../application-schema.md#fields-left-out).

A generic client can do the same for a kind that was unknown when you compiled the client.

```rust
let key = device.key("ltm/pool", "/Payments/checkout")?;
let read = Read::new(key.clone()).select(["members", "monitor"])?;
let view = device.load(&call, [read]).await?;
let mut draft = view.draft();
draft.set(view.get(&key)?, path!["members", "web1:8443", "ratio"], 5)?; // the generic edit
let preview = device.preview(&draft)?;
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
| `check` | Draft → the list of reasons why it cannot be previewed: each variant, link and requirement against the catalogue. Pure. | The same as `tx.check()`. A link must resolve to an object of the right kind in the view or in the draft. |
| `compare` | Draft, or an observed value and a desired specification, plus a comparison policy → difference set | Pure. Classifies drift, kept values and unknown values by field. |
| `preview` | Draft or difference set, optional other evidence → change preview | Pure. The one name of this step in every layer: a `prepare` stages and locks, so it is an effect. Runs `compare` on a draft first. Returns the prerequisites, the effects in a [safe order](../object-model.md#the-order-of-steps) and the protection. Also returns the affected paths, the requirements of the inverse and the blockers. |
| `qualify` | Preview, current route and operation scope → qualification | I/O. Examines the writer, permissions, support, baseline, inverse and expiry again. A qualification gives no authority to write. |
| `adopt` | Reviewed mapping, managed fields and evidence → name bindings and ownership claims of existing objects, with no change to their fields | As [reconciliation](../reconciliation.md) says. A host import uses it. |
| `transaction` | In the facade: an appliance and an optional request ID → a transaction | Binds a draft to one device and to the journal of the adaptor. Its calls are in [one surface](#a-checked-change-without-an-estate). |
| `close` | Drain deadline → closed, or outstanding attempt IDs and diagnostics | Stops new calls and releases the sessions that the appliance owns. Does not change resources that the caller owns. |

A customer can implement only `ObservationSource`, or a user driver, as the [two entries](../layers.md#sources) say. Its `scan` can read a single key instead, or it can return an explicit unsupported outcome. A batch read can use a bounded number of `observe` calls instead. Direct reads and previews do not use an executor.

To submit a live edit, give the preview to the execution path of a host. That path does the checks and changes one authority. A live write always has a durable journal: the local journal of the convenient one-device API, or the durable execution ports of the host. An external orchestrator also stores the run or the prepared reference, so another process can inspect, resume, finish, abort or compensate the same intent. An object has no implicit `save()`. These are three separate decisions:

- apply the change
- save it to the persistent configuration
- activate the traffic.

### A checked change without an estate

You can bind an optional `ChangeExecutor` to the appliance client. The host supplies an ownership scope, a policy, approvals and a durable store. A caller that has only a reader can give a preview to another process. In the two cases, the executor receives the same canonical change.

```python
checked = executor.qualify(preview, scope)
if checked.ready:
    handle = executor.submit(checked.ref, approval, request_id)
    status = executor.status(handle)
```

| Operation | Contract |
|---|---|
| `qualify(preview, scope)` | Read the footprint and the dependencies again, and qualify the change and its inverse. Return an immutable candidate reference, the exact impact, the digest and the blockers. No effect. A changed baseline gives `StaleError` with the new preview. |
| `submit(ref, approval, requestId)` | Resolve the approved content, admit it conditionally and return a durable handle. If a request ID is used again for different content, that is a conflict. |
| `status(handle)` / `resume(handle, budget)` | Inspect the recorded outcome, or continue bounded work with the [worker contract](runtime.md#worker-backend-operations). After a timeout, you can still use the handle. |
| `restore(handle, approval)` | Examine the ownership and the verified effect again. Then request a compensation operation that has its own attempt identity. |

A program uses the executor through a [transaction](../layers.md#see-the-preview). Each call of the transaction is one call of the executor:

| Transaction | `ChangeExecutor` |
|---|---|
| `tx.qualify()` | `qualify(preview, scope)` |
| `tx.submit(approval)` | `submit(ref, approval, requestId)`, with `tx.request_id` |
| `run.status()` | `status(handle)` |
| `run.wait()` | `status(handle)`, then `resume(handle, budget)` until an outcome or the deadline of the run |
| `adaptor.recover()` | `resume` of each run in the journal that has no final outcome, and removal of what it left |
| `outcome.revert()` | `restore(handle, approval)` |

`tx.check()` is a different operation: a pure list of every reason why the end result of the edits is not valid.

The local `bigip-execution` package wraps one bounded change. It uses these parts:

- the validation in `bigip-object`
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

A codec can make a write of the whole pool necessary. Then the requested path stays one ratio, but the conflict footprint becomes the whole pool. The [merge rules](../naming.md#shared-writes) apply.

A source can prove the value but not have an adequate revision. That source can produce this difference, but the write does not qualify. A second read can find that an operator changed the value. Before you grant an effect, evaluate the field class and the baseline again.

## One meaning for each field

The model owns the portable values and the semantic interfaces. The pack supplies the rules. A native binding can parse its own representation. But for one semantics version, every source uses the same canonical comparison.

```text
Observation = key, facet, presence, projected fields, edges, coverage, provenance
Presence    = Present | Absent(proof) | VersionedAbsent(epoch, proof) | Unknown(reason)
Field       = Known(value, origin) | ExplicitNull | Unset | Unread(reason) | Opaque(rawRef)
              -- the FieldState of the model, as the layers give it
Origin      = Explicit | Default(defaultVersion) | Inherited(sourceKey, revision?) | Calculated
Edit        = the edits of a draft: set, clear, insert, remove, move_entry, link,
              set_settings, rename, move_folder, delete, add, add_part, reviewed, converge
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
| `ResourcePlanner.plan(diff, evidence)` | Checked semantic operations, requirements for dependencies and footprint, class of exposure and inverse recipe |
| `ResourceVerifier.evaluate(expectation, observations, time)` | Verified, converging with the time of the next check, diverged or unknown. Includes reasons and evidence. |

The default composition uses the implementations in the pack. To replace one operation, a customer registers a compatible implementation ID and version. Include the semantics digest of the replacement in expected projections, plans and audits. If the versions do not match, normalise again from adequate evidence, or do a new read.

A custom comparison cannot do these actions:

- change an unread value into absence
- grant ownership
- make a physical write footprint narrower.

## Why something is unavailable

`describe`, a gap in an observation and a blocker of a plan use one record, `Reason`:

| Field | Values |
|---|---|
| Class | `Supported`, which is qualified. `Unavailable`, for a technical limit. `Denied`. `Unproven`, when the evidence is incomplete. |
| Cause | A limit of the library or the protocol, a combination that nobody tested, provisioning, licence, role or scope, source or carrier, or a verification, inverse or guarantee that is not sufficient |
| Evidence | The facts that give the class, with their source, build and principal |

A temporary failure at run time is not a reason. It has its own problem record. A native syntax error or a 404 alone gives no class: tmsh gives a syntax error also for a module that is not provisioned. The adaptor classifies with reviewed native diagnostics and evidence of provisioning and access, or it returns the ambiguity.

**The states of an observed value.** Known, null, unset, not read, opaque, and in disagreement between sources. Each stays distinct.

- Absence is proved only when the source can see the object and covers its full identity.
- The source, time, facet and revision of each value stay comparable at the granularity of the plan. A REST revision does not bracket an effect in another domain of revisions, unless that relation is qualified.
- An alternative read adds provenance. A write on another route needs equivalent semantics, authority and evidence of effect, and a new qualification.
- When a codec must replace a container, the footprint of the edit widens to it before admission. A replace that would discard unknown or unowned content is blocked.

## Operations and their effects

A draft of a resource is one form of intent. The adaptor also has typed calls for operations that are not an edit of fields: install an artefact, publish a revision, drain a member, save the configuration, start a diagnostic capture. Some have an object key. Others address a collection, a scope, a job or a group. They all qualify and record their effects through the same executor contract. The native API keeps driver inspection and raw requests. To compose an operation that only the native API has, add a versioned semantic action and a binding with bounded effects and recovery.

| Contract | What it gives |
|---|---|
| Request | A stable operation ID and version, a typed subject and arguments, the change semantics, the proof and guarantee that the program asks for, and limits on intermediate states. The ID of the request is not the ID of an attempt. Enable, drain and force offline have their own semantics, also where the codec changes one field. |
| Expansion | The reads that it needs, forward and reverse, with coverage, facets, ownership, branches and typed outputs. The preview is bounded and deterministic for pinned inputs. It says which input is missing, gives a canonical graph of effects, and says which facts would give a different plan. |
| Footprint | Reads whose values must not change, intended changes, physical writes, implicit effects, external obligations and conflict scopes. These include membership of a collection, claims of uniqueness, owners of an apply, generated names and effects on a whole scope. A conflict check includes containment, such as an object in a declared folder, not only equal keys. The baseline and the exclusion are checked in the domain where the change occurs. |
| Native unit and exposure | The binding, principal, authority and verified incarnation, the transactions that it can join, the scope that it can write, and which state becomes visible at which boundary. Configuration, active revision, traffic, convergence of peers and persistence have separate outcomes. It names the atomicity and the rollback window. |
| Outcome and recovery | The identity of the submission, a receipt that names the attempt or other proof, a check of the state now, repeatability, cleanup and compensation. A pending task, a state that was already there, and an uncertain effect each give durable progress. An edit that was already satisfied, with no submission, gives no ownership. Compensation acts only on effects that are attributed or separately authorised, from the baseline now. |

**Who owns what.**

- The catalogue gives qualified facts and candidate routes.
- The adaptor makes a safe plan for one device from these facts and from the guarantee that the program asks for.
- The estate chooses placement, the order across authorities and the policy of the organisation.
- The application gives defaults for intent, such as the canary percentage, names and the rollout posture.
- A policy or an extension in another language can propose changes, or choose between eligible alternatives. The common validator calculates the footprint and eligibility again before execution.

Portable operations are in the canonical model or the shared operation schema. A pack registers the kinds, parameter types, facets, reference semantics, possible effects and limits of each one. A nontrivial expansion, encoding, decoding or verification is versioned code that is reviewed. Descriptors and typed calls of the bindings are generated from the stable shapes. Graph closure and conflict detection are shared algorithms.

**Strategy, inverse and integrity are results of qualification.** No kind has a fixed strategy. No verb implies an inverse, and a previous artefact is not an inverse until a restore is proved. An equal size is not a digest. Every effect has an owner and a rule for its evidence, also an effect that no caller asked for, such as a save that the device makes by itself.

### Compose before the native unit

1. **Build the graph of effects** for the full change, with implicit effects and the reads that discovery needs, before the planner gives phases or native units. A dependency can need the verified output, a pending claim, the active state or the absence of a predecessor. An edge of order alone is not such a condition.
2. **Expand until closed.** An implicit attachment can add an owner of an apply, and that owner can add a save or a replication. Discovery and the footprint run again on the provisional change, until they close within a declared scope and budget. An unknown mapping, missing visibility or an exceeded limit gives unresolved requirements.
3. **Check every operation of a candidate unit together.** Two steps that are each eligible can conflict on one table that a codec replaces, or on one declaration. Merge them against one baseline only when their semantics permit. A replace of a whole map and a patch of one entry need an explicit precedence, or they conflict. An ordered list keeps its insertion anchors. Join only changes whose meaning and verification stay the same.
4. **Pin** the graph and the qualification against the approved intent. A worker can use a declared output of a dependency and check it again. An implicit effect found late needs a new qualification before a unit that it affects is submitted.
5. **Run in parallel** only units whose footprints, conditions, inverses and cleanups are independent. A common task queue or batch API does not make two devices atomic together.

**Intermediate states.** There are three valid ways: prove that the state satisfies the invariants, prove that a qualified native unit hides it, or stop before any effect with a new strategy or an explicit maintenance option. Some native transactions validate after each queued operation. Others accept a sequence that would fail outside the unit. The binding proves both the validation rules and the visibility for the selected sequence. One order that succeeded does not prove another module or carrier. A sequence that needs exclusive capacity uses a shared conflict key for it, also when the objects differ.

**A guarantee for each boundary of effects.** One plan can hold an atomic switch of a reference, imports that recover separately, and a diagnostic step with best effort. A batch that stops early says which effects were verified, which are in doubt, and which dependants it held without a submission. The obligations stay if the user abandons the plan. A new desired revision can replace work that was not submitted, but first it accounts for the claims, temporary resources and possibly delivered effects of the earlier run.

**Outputs known only at execution**, such as a task receipt, an allocated address or a key that the device makes, can bind late if the approved plan fixes their meaning and scope. Execution records the output before a dependent submission, and qualifies the operations and claims again. A choice that changes the audience, the effects or the footprint beyond that scope needs a new preview and approval.

**Example.** Rotate the certificate of an HTTPS listener, change an entry of a shared data group that selects the next pool, and drain the old members:

- Stage the certificate and the key with versioned material. Qualify their install and their pairing.
- Qualify the attachment to the listener or profile, and the full write footprint of the data group. Find if the attachment and the edit of the record fit one fenced unit. If not, find an order whose intermediate TLS and routing behaviour meets the limits of the caller, or block the switch.
- Relink a shared TLS profile, replace a certificate that other profiles use, or use a new private profile: these are three different footprints.
- Keep the entries that an operator adds at the same time, or refuse the replace.
- Account for sync, and for a peer that still serves the old configuration, before the traffic policy advances.
- Verify the certificate that is served and the routing on each member that serves. Keep the old dependencies for recovery, and retire them after the checks of drain and retention.
- If the install succeeded and the reply of the switch was lost, inspect that switch attempt. Cleanup deletes no generation of a certificate while the bindings that serve are uncertain.
- The adaptor qualifies the part on one authority. The estate gives the members that serve and the barriers outside the device.

## How to bind a driver

The driver packages, `bigip-driver-*`, own the native APIs of the drivers, and the transport packages own the carriers. A **route** pairs a typed codec with a compatible driver. `bigip-adaptor` owns the codecs and the public interfaces for readers and routes, as the [layers](../layers.md#sources) say. Above this boundary, no public consumer matches on REST, tmsh, SSH, HTTP statuses or native transaction types.

```text
Appliance → registry → ResourceRoute → typed driver → transport
                           ↓
                    decoded fields → pack semantics → Observation
```

| Boundary | Contract |
|---|---|
| `DriverFactory.open` | Profile, trust and session settings → bound session, verified identity, build, dialect and handles for the supported capabilities |
| `RouteFactory.bind` | Driver handle, pack, supported versions and authority constraints → resource route or incompatibility |
| `ResourceCodec.request / decode` | Projection → typed native read. Native reply → fields, missing paths, identity evidence and coverage. Internal to a route. |
| `ResourceRoute.read / scan` | Canonical request → decoded record or page, with provenance and classified problems |
| `ResourceRoute.encode / qualify` | Semantic operation and fresh evidence → protected native operation, actual footprint, inverse capability, expiry and proof, or refusal |
| `ResourceExecutor.submit / inspect` | Admitted attempt and protected operation → receipt or delivery outcome. Attempt and receipt → effect evidence. |
| `ResourceRoute.readback` | Operation and evidence requirements → observations. The verifier that evaluates them is the same one that a rehearsal uses. |

A route factory can be a typed constructor that captures its driver. Erase the type at the boundary of the resource route.

- A new dialect supplies its own factory and codecs.
- An SSH carrier for the same tmsh driver changes no pack semantics.
- A site that has a canonical reader can implement `ObservationSource` directly.
- A custom backend for writes must separately obey the [execution contract](../execution-contracts.md#public-ports).

Register a route by kind or family, operation, facet, schema range, supported build, dialect and semantics version. Intersect the capabilities, then resolve the route in the explicit order of the profile. Reject equal priorities that are ambiguous, and reject recursive dependencies.

An alternative route is eligible only if all these conditions are true:

- The semantics are equivalent.
- The caller has permission.
- There is proof that the operation was not sent.

If a write was possibly delivered, never retry it on another route. An alternative observation is separate evidence with its own source.

## Native capabilities and ownership

A program can discover each capability independently. Profiling, connection samples and the inspection of native endpoints are optional extensions of a driver. An ordinary reader does not have to define their methods.

| Port | Operations and result |
|---|---|
| `HttpExchange` | Send a prepared exchange one time. Return the status, the repeated headers and a bounded byte stream. The REST driver owns the pages, the envelope errors and the refresh of its own session. |
| `TmshCarrier` / `ShellCarrier` | Run a prepared request with separate output streams, an exit status and completion, as the [transports](../layers.md#transports-under-each-driver) say. SSH and shell over REST each implement them, and the evidence of the command and of its exit must be complete. A `ByteSource` reads a bounded artefact stream. |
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

**Equivalence is for one operation and its proof**, also between two drivers for the same object. It compares the canonical arguments, the coverage of effects and facets, the unowned state that stays, the intermediate behaviour that is visible, the conflict protection, and the verification and recovery. A different encoding or transport alone changes nothing. A change of the approved footprint, principal, confidentiality, exposure or guarantee needs a new qualified candidate and its approval. A route with fewer rights can add read evidence, but it does not inherit the write qualification of another route. A route that is unavailable during preparation gives a reason on that candidate. An operation that possibly ran gives an attempt to inspect.
