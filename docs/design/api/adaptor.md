# The appliance adaptor

This page is part of the [design](../workspace.md). The [language manuals](../../../bindings/README.md) describe the functions that are available.

[Public API conventions](README.md) · [Device contracts](../workspace.md#driver-and-transport-contracts) · [Packs](../application-schema.md#module-packs)

**One front door.** A program opens one `Adaptor`. It holds the sessions, the providers and the journal of the program. `adaptor.device(authority)` gives the `Device` of one authority in Python, and every verb for one device is on it: `load`, `extend`, `scan`, `describe`, `key` and `transaction`. There is no second constructor and no device argument on the adaptor.

| Step | The one way |
|---|---|
| Open | `Adaptor.open(drivers, providers=…)`, or `AsyncAdaptor.open` in the async form. `drivers` maps each authority to one driver. Use a [composed driver](#trees-of-drivers) when the authority needs multiple drivers. |
| One device | `device = adaptor.device("east-a")` |
| Read | `view = device.load(kind, name=…, follow=[…])`, then `device.extend(view, follow=[…])` |
| Write | `with device.transaction() as tx:`, then `tx.edit`, `tx.load`, `tx.preview` and `tx.commit` |
| Wait and recover | `tx.run`, `run.outcome()`, `run.status()`, `run.stop()`, `adaptor.run(id)`, `adaptor.recover()`, `outcome.revert()` |
| Offline | `view.draft()` of an archive, then `draft.preview()`. It gives the ordered steps and required reviews from the loaded evidence, with no I/O. |

You can use it in a script, an inventory collector, a controller or a worker. It can read, compare and preview a change without a deployment key, role, topology, release or queue. A secret resolver, a session factory and the sources of the customer are providers of the adaptor, as [operations](operations.md#secrets-and-sessions) say. An archive uses an offline authority that the caller assigns, and its provenance is explicit.

## Follow a read from driver to typed view

Open the adaptor with a map of authorities and drivers. Load the objects and required links. Use the resulting view to inspect what the source established. Open a [transaction](../../glossary.rst#term-Draft) and preview a draft when you need to change the device.

<a id="adaptor-flow-diagram"></a>

<!-- diagram: linked projection-flow -->

![A native reply and catalogue definitions enter the object model. The binding projects a typed view.](../../guides/projection-flow.svg)

[Read objects with the Python adaptor](../../../bindings/python/docs/adaptor.md#read-an-object-and-follow-its-links) · [Find device methods in the Python reference](../../../bindings/python/docs/reference/adaptor/index.md) · [Diagram source](../../guides/projection-flow.dot)

<a id="adaptor-worked-example"></a>

Run the SCF example with the Python binding installed. It prints a listener, the referenced pool and monitor settings, and the DNS objects.

```bash
python bindings/python/examples/adaptor/archive.py scf fixtures/archive-objects.scf
```

## One pool without an estate

In this Python example, the host supplies the drivers.

```python
with Adaptor.open(drivers) as adaptor:
    device = adaptor.device("east-a")
    view = device.load("ltm/pool", name="/Payments/checkout")
    pool = view.ltm.pools["/Payments/checkout"]
    for member in pool.members.values():
        print(member.name, member.ratio)

    with device.transaction() as tx:
        tx.edit(pool).members["web1:8443"].ratio = 5
        tx.load()
        preview = tx.preview()
        print(preview.changes, preview.blockers)
```

`load` does one logical read and returns an immutable [view](../object-model.md). When you look up an object in the view, the result shows absent, incomplete and unsupported separately. Access to a loaded member does no I/O. To read more links, call `device.extend(view, follow=[…])`.

## Page a configuration observation in Rust

Pin a loaded view with `bigip_control::inventory::Snapshot`. Run each query
through that snapshot to select a concrete kind, an optional partition and
a set of fields. Each scan returns canonical object keys and each selected
field with its source. Related scans share the snapshot revision, and
`Snapshot::view()` gives the same view for following relationships.

A page reports its snapshot revision and an optional continuation. After
cancellation, resume with the last saved continuation and a fresh call
against the same scan. A change of query needs a new scan. A new load needs
a new snapshot. Continuations stay in the current process.

An exhausted scan can have incomplete device coverage. Check `is_complete()`
and `refusal()` on the inventory before reasoning about missing objects. Page
limits bound results returned to the caller. The initial load still follows
the selected driver's collection reads.

A [transaction](../layers.md#edit-through-the-transaction) is a [draft](../object-model.md#changes-to-objects) bound to one device. It records its baseline, the paths that you touched and the clears that you requested. `preview` uses the observations that `tx.load()` read and the evidence of capabilities. If an input is missing, the preview shows it as a requirement. `preview` never reads or writes the device, and it never adopts an object implicitly. If you want ownership and rollout management later, the same edits can become a [listed application component](../application-schema.md#fields-left-out).

A generic client can do the same for a kind that was unknown when you compiled the client. A known kind makes its key with its class, such as `ltm.Pool.key(path)`. `device.key(kind, path)` is only for a kind that the program does not know.

```rust
let device = adaptor.device("east-a")?;
let key = device.key("ltm/pool", "/Payments/checkout")?;
let read = Read::new(key.clone()).select(["members", "monitor"])?;
let view = device.load(&call, [read]).await?;
let mut tx = device.transaction();
tx.set(view.get(&key)?, path!["members", "web1:8443", "ratio"], 5)?; // the generic edit
tx.load(&call).await?;
let preview = tx.preview()?;
```

The two examples must have a complete projection of the requested member. The member keys in the examples are short forms. The pack resolves them in the partition of the pool, and an ambiguous key is rejected.

An archive and a live session have the same read API. A difference in provenance or coverage stays visible, even when the values are equal.

## Public operations

| Operation | Inputs → result | Behaviour |
|---|---|---|
| `Adaptor.open` | The drivers of each authority, and providers → adaptor | The one constructor. A source of the customer registers with `adaptor.add_source`. |
| `adaptor.device` | Authority → appliance | Makes sure that the live identity is correct when it first connects. |
| `describe` | Kind, optional paths and operation → schema, semantics version, coverage and capabilities | Local lookup. Reports unsupported and unknown separately. |
| `key` | Kind, full path, optional parent → key | Validates the namespace, makes aliases canonical and keeps a stable identity. |
| `observe` | Key, projection, facet and consistency requirement → observation | I/O. The default facet is the running configuration. Returns evidence for one key, for a collector or an auditor. A program that follows links or makes changes uses `load`. |
| `observe_many` | Bounded list of reads, each with a unique tag → tagged outcomes | I/O. Each tag gets a result or a problem. Compatible reads can be grouped, but the operation does not promise an atomic snapshot. |
| `scan` | Scope, projection, filters, order, limit, cursor → page of observations | I/O. Shows which filters were evaluated locally. To discover objects, use a projection of keys only. |
| `load` / `extend` | Reads, requested links, budgets for depth and size → immutable view. `extend` also takes an earlier view. | I/O. Reads in batches, removes duplicates by key and facet, and finds cycles. Keeps the reason for each missing link. `extend` returns a new view and does not change the earlier view. |
| `compare` | Draft, or an observed value and a desired specification, plus a comparison policy → difference set | Pure. Classifies drift, kept values and unknown values by field. |
| `check`, `preview`, `qualify`, `submit`, `commit` | On the [transaction](../layers.md#see-the-preview), never on the appliance | `check` and `preview` are pure. `preview` is the one name of this step in every layer: a `prepare` stages and locks, so it is an effect. It runs `compare` first, and returns the prerequisites, the effects in a [safe order](../object-model.md#the-order-of-steps), the protection, the affected paths, the requirements of the inverse and the blockers. `qualify` reads again. |
| `adopt` | Reviewed mapping, managed fields and evidence → name bindings and ownership claims of existing objects, with no change to their fields | As [reconciliation](../reconciliation.md) says. A host import uses it. |
| `transaction` | Optional request ID and run deadlines → a transaction | No I/O. Binds a draft to the device and to the journal of the adaptor. |
| `close` | Drain deadline → nothing | Stops new calls and releases the sessions that the appliance owns. A run that is not complete stays in the journal, and `adaptor.recover()` continues it. Does not change resources that the caller owns. |

### Review an AS3 tenant

With the `document-types` feature, parse the ADC declaration and call
`blocking::Device::as3_workload` with the reviewed tenant, owner and request
ID. Drafting makes no device request. The declaration covers the tenant's
entire partition.

Call `Transaction::compare` with a bounded `Call` to obtain the baseline and
request an AS3 dry run for that tenant. This uses the appliance and requires
write permission because AS3 can record comparison state. Review the
transaction preview and tenant review before admission. Treat an
unavailable comparison, a changed baseline or an unqualified deployment
route as a hold.

### Bounded configuration discovery over REST

The Rust `managed::ManagedReads` reader can inventory one concrete REST
configuration kind in one partition. Supply an `InventoryRequest` with
catalogue field names, a page size and a total row budget. An empty field
set requests just identity and generation. The reader sends the projection
and partition filter to BIG-IP, checks each returned object's partition,
and verifies the same appliance and build before and after the collection.
If the collection exceeds the budget, the call fails with no partial result.

Use the results for discovery. An offset scan of the running configuration
does not prove a single device revision or visibility into objects the
account could not see. An omitted selected field remains unread. Use a
regular load when you need expanded child objects or change qualification.

Build an owned `bigip_control::inventory::ProjectedSnapshot` from one or
more captured projections when different queries should share the same
data. The captures must agree on authority, member and software build.
Repeated object keys are refused so a second capture cannot overwrite
earlier evidence. The view records the oldest capture time, and each
object keeps its source generation.

```rust
let captured = ProjectedSnapshot::new(&call, [virtuals, pools])?;
let snapshot = captured.snapshot();
let pool_scan = snapshot.scan(&call, pool_query)?;
let first = pool_scan.page(&call, page_size, None)?;
let linked_pool = snapshot.link(&virtual_key, "default-pool")?;
```

The pages and relationship lookups use the assembled view without more
device I/O. Use `Snapshot::link` to distinguish an omitted link field
from an explicitly unset one. Missing targets stay unresolved when the
capture lacks coverage. The revision identifies this in-process view.
Different collection requests can finish at different times, so it
carries no device-wide consistency or proof of absence.

### Identify system objects

Use `inventory::Row::classification()` on a pinned inventory row or
`inventory::Classification::of(&observation)` on a full record. Both
return `System`, `User`, or `Unknown`. A classified record carries the
marker's catalogue field, source and observed revision. A row can return
the classification even if its displayed fields omit the marker.

The native C, C++ and Go observations expose the same result through
`bigip_observation_classification`, `Observation::classification()`
and `Observation.Classification()` respectively. The C and C++ evidence
strings borrow the observation. Go copies the evidence and keeps it
readable after the view closes. Swift exposes an owned
`Observation.classification` with marker evidence on the `.system` and
`.user` cases. Ruby's native observations expose a frozen
`Observation#classification` with a symbol kind and copied evidence.
Python exposes an immutable `ObjectClassification` on
`View.observation(key).classification` and on inventory observations,
with a string kind and optional marker provenance.
In Node.js, the async and sync `ObservedObject.classification` values
use the same discriminated union, with exact `bigint` revisions in known
classifications and decimal strings in JSON.

The browser SDK uses the same value on hosted REST projections, loaded
views and local inventory pages. On capture import, the SDK derives the
classification again from the marker in the supplied observation. The
import can validate the document's format, and the caller supplies its
source trust.

The SDK currently uses the explicit `built-in` marker on security log
profiles. It accepts known Boolean markers or the catalogue's
`enabled` and `disabled` text values. Other kinds, unread markers,
defaulted values and conflicting sources yield `Unknown`. Object
classification does not establish write permission or workload ownership.

### Refresh selected inventory collections

Keep a `ProjectedInventorySet` when a long-running observer tracks a fixed
plan of collections. Resolve device audit hints to the plan's exact kind and
partition before asking for a refresh. For a move between partitions, include
both scopes in the same call.

```rust
use bigip_control::inventory::{InventoryScope, ProjectedInventorySet};

let affected = InventoryScope::from(&pool_request);
let mut inventory = ProjectedInventorySet::capture(
    &call, &managed_reader, [pool_request, virtual_request],
)?;
inventory.refresh(&call, &managed_reader, &[affected])?;
let refreshed = inventory.snapshot(&call)?;
let snapshot = refreshed.snapshot();
```

The refresh reuses the captured field selection and row budget, deduplicates
scopes, and verifies the pinned identity on every selected collection read.
All replacements publish together under one new discovery revision. A
failed refresh leaves the previous captures and their revision available with
their original ages. Report the refresh failure as part of the caller's
coverage. If the running member or build changes, capture a new plan against
the newly verified reader.

Use `projection` to replace only an affected collection in a consumer index.
Use `snapshot` for joins that need the combined view. Repeated lookups share
that view until the next successful refresh. Each collection retains its
capture time and the view records the oldest one. A removed row disappears
from the updated discovery view. A missing row still carries no proof of
device-wide absence.

Control Offsite exercised create, rename and delete through native audit
streams with periodic scans disabled. Use the same sequence when qualifying
an SDK-backed observer. [Audit refresh evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/d474102880fb46128b7ddd2bf02bd53e27e85b35/docs/lab-validation.md#audit-driven-search-refresh)


A customer can implement only `ObservationSource`, or a user driver, as the [two entries](../layers.md#sources) say. Its `scan` can read a single key instead, or it can return an explicit unsupported outcome. A batch read can use a bounded number of `observe` calls instead. Direct reads and previews do not use an executor.

A live write goes through a transaction, and always has a durable journal: the journal of the adaptor, or the durable execution ports of a host behind it. Another process finds the same run with `adaptor.run(id)`. An object has no implicit `save()`. These are three separate decisions:

- commit the change
- save it to the persistent configuration
- expose it to traffic.

### The executor port of a host

A program never calls this port. It uses the transaction. A host binds a `ChangeExecutor` to the adaptor, and the convenient API binds a local one with the local journal. The host supplies an ownership scope, a policy, approvals and a durable store. A caller that has only a reader can give a preview to another process. In the two cases, the executor receives the same canonical change.

| Operation | Contract |
|---|---|
| `qualify(preview, scope)` | Read the footprint and the dependencies again, and qualify the change and its inverse. Return an immutable candidate reference, the exact impact, the digest and the blockers. No effect. A changed baseline gives `StaleError` with the new preview. |
| `submit(ref, approval, requestId)` | Resolve the approved content, admit it conditionally and return a durable handle. If a request ID is used again for different content, that is a conflict. |
| `status(handle)` / `resume(handle, budget)` | Inspect the recorded outcome, or continue bounded work with the [worker contract](runtime.md#worker-backend-operations). After a timeout, you can still use the handle. |
| `restore(handle, approval)` | Examine the ownership and the verified effect again. Then request a compensation operation that has its own attempt identity. |

Each call of the [transaction](../layers.md#see-the-preview) is one call of the executor:

| Transaction | `ChangeExecutor` |
|---|---|
| `tx.qualify()` | `qualify(preview, scope)` |
| `tx.submit(approval)` | `submit(ref, approval, requestId)`, with `tx.request_id` |
| `run.status()` | `status(handle)` |
| `run.outcome()` | `status(handle)`, then `resume(handle, budget)` until an outcome or the deadline of the run |
| `adaptor.run(id)` | `status(handle)` of the run with that request ID |
| `run.stop()` | `resume` with a stop: an abort before the switch |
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

A codec can make a write of a whole list necessary, such as the pools of a wide IP. Then the requested path stays one ratio, but the conflict footprint becomes the whole list. The [merge rules](../naming.md#shared-writes) apply.

A source can prove the value but not have an adequate revision. That source can produce this difference, but the write does not qualify. A second read can find that an operator changed the value. Before you grant an effect, evaluate the field class and the baseline again.

## One meaning for each field

The model owns the portable values and the semantic interfaces. The pack supplies the rules. A codec can parse its own native representation. But for one semantics version, every source uses the same canonical comparison.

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

## Stream a verified encrypted UCS

Pass the acknowledged UCS artefact reference and the enrolled physical
member and build to `Device::fetch_encrypted_ucs_to`. This streaming entry
uses the verified iControl REST route and reads the archive in requests of
at most 1 MiB. It checks the encrypted prefix before writing any bytes.
After all parts arrive, it verifies the byte count, SHA-256 digest and
device identity before returning a receipt.

Use a caller-owned private staged writer. A failed transfer can leave
partial bytes in that writer. Publish the staged output only after the SDK
returns a receipt, then apply the host's durability and retention policy.
The async entry takes ownership of the writer and returns the same receipt.

```rust
let receipt = device.fetch_encrypted_ucs_to(
    &call, &enrolled_member, &archive_reference, byte_limit, &mut staged_writer,
)?;
```

A browser can request the [checked receipt from an enrolled host](../../../bindings/wasm/README.md#read-an-encrypted-ucs-receipt-from-a-host).
The enrolled host retains the archive in private staging.

Archive creation, remote cleanup and restore have separate permissions and
receipts. This entry only downloads an existing encrypted UCS.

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
5. **Stop at a reboot or a restore.** It is a boundary. No pending task or handle spans it, and the plan shows the boundary.
6. **Run in parallel** only units whose footprints, conditions, inverses and cleanups are independent. A common task queue or batch API does not make two devices atomic together.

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

The driver packages, `bigip-driver-*`, own the native APIs of the drivers, and the transport packages own the carriers. A **codec** joins one driver to the adaptor. `bigip-adaptor` owns the codecs and their two interfaces, as the [layers](../layers.md#sources) say: [`Source`](../layers.md#sources) for reads and [`Transactions`](../layers.md#the-parts) for writes. A **route** is the codec, the driver and the principal that the registry selects for one step. Above this boundary, no public consumer matches on REST, tmsh, SSH, HTTP statuses or native transaction types.

```text
Appliance → registry → codec (Source, Transactions) → driver → transport
                           ↓
                    decoded fields → pack semantics → Observation
```

| Boundary | Contract |
|---|---|
| `DriverFactory.open` | Connection, trust and session settings → bound session, verified identity, build, dialect and the native operations of the driver |
| The registry | Driver, pack, supported versions and authority constraints → a codec for each kind and operation, or incompatibility |
| `Source.read` | The codec encodes a projection as a native read, and decodes the reply → fields, missing paths, identity evidence and coverage, with provenance. A readback is a read. The verifier is the same one that a rehearsal uses. |
| `Transactions` | The codec encodes semantic operations as units, and each lock, stage, submit, resolution, revocation and release as native steps. Qualification gives the footprint, the inverse capability, the expiry and the proof, or a refusal. |

There is no other port at this seam.

- A new dialect supplies its own factory and codecs.
- An SSH carrier for the same tmsh driver changes no pack semantics.
- A site that has a canonical reader can implement `ObservationSource` directly.
- A custom backend for writes must separately obey the [execution contract](../execution-contracts.md#public-ports).

Register a codec by kind or family, operation, facet, schema range, supported build, dialect and semantics version. Intersect the capabilities, then select the route in the explicit order of the profile. Reject equal priorities that are ambiguous, and reject recursive dependencies.

An alternative route is eligible only if all these conditions are true:

- The semantics are equivalent.
- The caller has permission.
- There is proof that the operation was not sent.

If a write was possibly delivered, never retry it on another route. An alternative observation is separate evidence with its own source.

## Caches

A [configuration cache](../../glossary.rst#term-Configuration-cache) can
wrap the ordered driver or one child. Use it for queries that can accept
retained configuration. In Rust, a normal device `load` can use the configured
cache. Use `load_kept` for a lower age limit or `load_fresh` for a source
read. Check the native manual for the cache call in your language.

- Only `load_kept` and `names_kept` can give a kept answer. Every other read takes `Call::accept_kept` off its call and goes past each cache, also if the program put it there. A baseline, a qualification, a readback and a recovery are such reads, so an old answer never protects a write.
- The time in `load_kept` limits the age. A cache gives the time that is permitted to the source behind it, so two caches never add their ages. `View::read_at` is the start of the oldest read that the view uses.
- All caches of a device share one `Changes`. `Changes::watch` goes around the writes of the device. Each write empties every cache, also after a refusal. While a write runs or is in doubt, the caches give and keep nothing.
- `Changes::peer` makes the record of a device that can get the changes, such as a peer with automatic ConfigSync.
- A write that does not go through `Transactions`, such as a file or a ConfigSync push, uses `Changes::begin` and `Changes::end`.
- A cache keeps configuration only. It does not keep statistics, state of the running device, a partial answer or `sys/crypto/key`. It seals each secret field first. If a text that the catalogue does not describe can contain a secret, it does not keep the answer.
- `Source::names` reads the names of a kind without its settings. REST has such a read. For another driver, the names come from a read of the whole kind.

The cache does not see a change by another program.
Empty the caches after such a change.

Each language has the same calls. The spelling follows the rules of the language.

| Call | Effect |
| --- | --- |
| Device and estate `load` | In a binding, each device answers. In Rust, use `load_fresh` for this read. |
| Device and estate `load_kept` | Permits a cache answer within an age limit. Java, Kotlin, Ruby, Tcl and Node.js have it on the device only. |
| Device `names`, `names_kept` | Read the key of each object of a kind, without its settings. |
| Device `caches` | Gives the entries, bytes, hits, misses and open writes of each cache, with an inner cache before the outer one. It does not ask the device. |
| Device `clear_caches` | Empties each cache of the device. |
| View `read_at` | Gives the time of the oldest answer in the view. An archive has no such time. |

## Trees of drivers

A REST, tmsh, tmctl or archive driver has a name. The default is its type, such as `rest`.
Give a second driver of the same type another name. A view gives the name as the source of a
field, and errors and the journal have it. A recovery needs the name that the run had.

`Adaptor::open` takes one `Driver` for each device. A `Driver` can be a single native driver, a cache around a driver, or a
[composed driver](../../glossary.rst#term-Composed-driver) with a selection rule.
Compose the driver before giving it to the adaptor. The adaptor binds the tree from its leaves up without I/O. A leaf gives a `Source`, its `Transactions` and its statistics route. `Cached` and `Ordered` take such parts and are such parts, so no code above them knows the form of the tree.

<a id="driver-composition-diagram"></a>

<!-- diagram: linked driver-composition -->

![The adaptor receives one driver for an authority. An optional cache wraps an ordered driver that can use REST, tmsh and tmctl against the same physical member.](../diagrams/driver-composition.svg)

[Diagram source](../diagrams/driver-composition.dot)

In Rust, `ListDriver::new(children, ListRule::Ordered)` builds the ordered
driver. Use `Driver::from(list).cached(options)` to cache the whole
composition, or cache a child before you add it. Existing arrays and vectors
convert to the same rule.

`Driver::routed(primary, routes)` attaches specialised routes to one bare REST
or tmsh driver. Each route keeps the primary's bound connection and account.
For tmsh over REST, the TMUI route uses the original HTTPS binding. ASM over
shell must derive from the primary tmsh connection. A ZoneRunner shell uses
that same connection. Attaching a route does not select an alternate member or
change qualification. A routed driver fits in an ordered list or a cache.
See the [Tcl composition example](../../../bindings/tcl/docs/reference/adaptor/adaptor.md#compose-a-primary-driver-with-operation-routes).

A primary read tries the next driver only after a failure that proves the
request was not sent. A later driver can supplement a successful answer
under the same-member checks. For writes, the rule tries to qualify one
driver for the entire change. An ordered set of native groups requires
explicit approval before admission. A cache cannot satisfy the reads that
protect the admitted write.

- **Names.** `NamedSource` and `NamedWrites` go around each leaf. The name is in the provenance, in the errors and in each `Unit`. Names in a tree are unique. The journal keeps the name in the `driver` member of the unit. A unit of an earlier version has no name, and its route selects the driver.
- **Questions, not names.** A list asks a driver if it has the shell or the engines (`Transactions::shell`, `Transactions::engines`). It does not look for the name `rest`.
- **One device.** `Source::hardware` gives the base MAC, from `/cm device`, or from `/sys hardware` if the account sees no device in that list. `Ordered` compares it, the version and the build when a second driver is used, and again at each qualification. `submit` refuses a driver that did not give it. A read through such a driver has only the version and the build as evidence.
- **One record of writes.** The adaptor makes one `Changes` for each device with a common epoch, and puts `Changes::watch` around the root of the tree. A run in doubt from an earlier process is added from the journal before the first cached read.
- **Archives.** An archive has no writes, so it cannot be in a list with other drivers.

## Native capabilities and ownership

A program can discover each capability independently. Profiling, connection samples and the inspection of native endpoints are optional extensions of a driver. An ordinary reader does not have to define their methods.

| Port | Operations and result |
|---|---|
| `HttpExchange` | Send a prepared exchange one time. Return the status, the repeated headers and a bounded byte stream. The REST driver owns the pages, the envelope errors and the refresh of its own session. |
| `TmshCarrier` / `ShellCarrier` | Run a prepared request with separate output streams, an exit status and completion, as the [transports](../layers.md#transports-under-each-driver) say. SSH and shell over REST each implement them, and the evidence of the command and of its exit must be complete. A `ByteSource` reads a bounded artefact stream. |
| Native operations of each driver | Each driver gives the operations of its own API, with their native names and options: REST requests, transactions and tasks; tmsh commands and `cli transaction`; WAF requests and bulk tasks; Declarative API declarations; archive reads. No port merges them. The codecs use them. A single read of a present object has exactly one match, and a scan validates every key and the boundary of the collection. A missing response never proves a rejection. |
| `Snapshot` / `Profiler` | Optional extensions of a driver, with its native calls. Collect a scoped archive or a bounded sample. Return the source, interval, identity, coverage and a protected reference. Samples can supply a gate through an evidence provider. |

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

## Read RRD history

The REST sampler can read four fixed device-wide RRD datasets through the
authenticated utility session. The first and last identity reads must match
the member and build that opened the sampler. Each call reads one dataset
without creating a file. The result carries the dataset, requested time
window, observed cadence and an optional value for each selected column.

```rust
use bigip_control::{stats::rrd::{Dataset, Query}, Call, Device, Error};

async fn read_connections(
    device: &Device, start_unix: u64, end_unix: u64, call: &Call,
) -> Result<(), Error> {
    let query = Query::new(Dataset::Connections, start_unix, end_unix, 60)?;
    let sample = device.rrd_history(call, query).await?;
    for row in sample.history.rows {
        println!("{} {:?}", row.unix_seconds, row.values);
    }
    Ok(())
}
```

Set a call deadline when a caller needs one. The appliance command also
limits its execution time and response size. Choose an absolute window
aligned to the requested resolution when the intended archive cadence
matters. Read the observed cadence from the reply before charting. RRD rows
report consolidated averages, and unknown values retain their own state. Use
the row timestamps to assess freshness.
[RRDtool fetch format](https://oss.oetiker.ch/rrdtool/doc/rrdfetch.en.html)

The Rust shell reader also works with a separately authenticated shell
carrier. Use the REST sampler for the built-in physical identity check.

## Read audit and LTM log evidence

Use the Rust SDK's log reader with a provisioned, separately verified stream
for each device and log. Construct a LogOrigin from the host's authority,
physical device and software identity, and either the audit or LTM source.
Pass incoming newline-framed bytes and the host receipt time to LogReader.
A line may span input chunks. On disconnect or reported loss, call
LogReader::interrupted and reconcile the affected source before resuming at a
fresh line boundary.

The reader recognizes successful audited object creation, modification,
deletion and rename. It also distinguishes LTM pool-member monitor state
from session state. It emits a gap when it discards a line over 16 KiB, then
continues at the next newline. It does not derive device identity or receipt
time from the payload. Unknown or malformed signals are skipped. Treat
recognized records as hints for an authoritative read. An audit event with no
exact pool scope requires a broader reread, and a monitor hint alone does not
establish pool availability.

## Export original RRD files

Use `Device::rrd_archive_with` with an explicit `stats::rrd::archive::Provider`
qualified for the selected dataset, account and running build. The provider
must establish a consistent snapshot, for example by holding an open descriptor
under a lock that the appliance writer also honours. It must open the canonical
regular file without following a symlink, bound the transfer from that file,
and report its physical origin and evidence. A plain SFTP download does not
establish those guarantees.

The request chooses a fixed dataset and byte ceiling. The SDK binds the
provider to the device authority and verifies the member, running build and
boot before and after transfer. It checks the provider's receipt, byte count,
SHA-256 and RRD header before releasing the unchanged bytes. The SDK does not
decode the native database or write a local file.

Prior TMOS 21.1.0.4 build 0.0.3 inventory observed the canonical connections
and throughput files and their version 0003 headers. That inventory left
writer coordination unverified. Stock REST, SSH and SFTP do not currently
provide a qualified raw snapshot route. Use the bounded history sampler above
when consolidated values meet the application's needs.
