# Shared catalogue and native bindings

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Object model](object-model.md) · [Native types](native-types.md) · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Naming and ownership](naming.md) · [Planning rules](planning.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

A person writes each fact about BIG-IP one time, in one place. Generators make the application schema, the library, the bindings and the manuals from that fact. Thus every binding gives the same objects, with the types of its own language. You can follow links from any object to the next object. You write changes with the same types.

```python
vs = estate.device("east-ltm").ltm.virtuals["/Common/checkout"]

vs.default_pool.members["/Common/web1:8443"].destination.ip    # ipaddress.IPv4Address
vs.destination in ipaddress.ip_network("10.2.0.0/16")          # True
cert.expiration_date - datetime.now(UTC)                       # timedelta
```

## Trace one field from catalogue to binding

A catalogue definition identifies a native kind, its fields and its links. The adaptor combines that definition with native reply evidence. The binding presents the result as [Python fields](../glossary.rst#term-View) and object links.

<a id="shared-catalogue-flow-diagram"></a>

<!-- diagram: linked projection-flow -->

![A native reply and catalogue definitions enter the object model. The binding projects a typed view.](../guides/projection-flow.svg)

[Read objects with the Python adaptor](../../bindings/python/docs/adaptor.md#read-an-object-and-follow-its-links) · [Find archive fields in the typed view](../../bindings/python/docs/reference/adaptor/archive.md) · [Diagram source](../guides/projection-flow.dot)

<a id="shared-catalogue-worked-example"></a>

Run the SCF example with the Python binding installed. It prints a listener, the referenced pool and monitor settings, and the DNS objects.

```bash
python bindings/python/examples/adaptor/archive.py scf fixtures/archive-objects.scf
```

## Why share it

If people write the same fact in many files, the copies become different. Then two bindings can give different results for the same field, and a manual can omit a field or an operation. One source prevents this.

## Sources

| Fact | Written in | Generated from it |
|---|---|---|
| Kinds, fields, types, links, versions | Data files of the [pack](application-schema.md#module-packs) | JSON Schema, Rust types, binding classes, reference pages |
| Field descriptions | Beside the field in the pack | Manuals, docstrings, editor help |
| Operations, inputs, results and errors | Rust types and their doc comments | Protocol reference, binding request and result types |
| Guides and examples | By hand, linked by ID | Links and coverage |

The sources of a pack have three layers.

1. **Captured.** Route lists, property tables and data from devices. Each item has its BIG-IP version and its origin. Nobody edits this layer.
2. **Reviewed.** The items that a person adds or corrects: links, value types, names, descriptions and field classes.
3. **Compiled.** One normalised catalogue with a digest. Every generator reads this file and no other file.

If two captured sources do not agree, a reviewed entry must give the correct value. If there is no such entry, the build fails. When a new BIG-IP version is captured, the build lists the changes and the items that a person must review.

```yaml
kind: ltm/virtual
fields:
  default-pool:
    shape: reference
    to: [ltm/pool]
    reverse: virtuals
    summary: Pool used when no policy or iRule selects another.
    native: {rest: pool, tmsh: pool}
  destination:
    type: destination
    summary: Listener address and service port.
    native: {rest: destination, tmsh: destination}
  profiles:
    shape: map
    entry: {shape: reference, to: {family: profile}, settings: [context]}
    native: {rest: profilesReference, tmsh: profiles}
```

One object can have more than one tmsh path. For example, `net vlan` and `net fdb vlan` show the same VLAN, and an address list has three paths. The catalogue gives one primary kind and lists the others as aliases. Thus a link never leads to two objects.

Every item has one ID, such as `ltm/virtual#default-pool`. Errors, manuals, tests and coverage all use this ID. Application documents and bindings use the same field name. Each language changes only the case of the name, as in `default_pool`, `defaultPool` or `DefaultPool`.

If you add a field to a pack, the generators change the schema, the library, the bindings and the manuals. You make no other change by hand. But new device behaviour must have driver code.

### Four responsibilities

The catalogue has four parts. Each has its own version.

| Part | Content and limit |
|---|---|
| Canonical semantics | Stable IDs of kinds, fields, parts, actions and facets. Identity, aliases, defaults, inheritance, order and keys of collections, forms of content, comparison and edit semantics. Two projections can share evidence, but two objects that are written separately keep separate identities. A part that has an address can be in the collection of its owner and have its own facet. |
| Native mapping and codecs | Reads, writes, forms and native side effects for each driver and build. A change of behaviour that a field map cannot express is reviewed code, with a versioned codec ID. Mapping and verification keep the loss and the provenance. |
| Capability and evidence | For each operation and field: principal, authority and scope, driver and carrier, feature or provisioning, build and platform, atomic unit, verification, inverse and the limits of the evidence. A dimension that varies is a predicate. |
| Interchange and binding metadata | One interface schema for the shared IDs of operations and records, with handwritten overlays for each language. The semantic, execution and pack compatibility each have their own pin, separate from generated manuals and compiler builds. Private captures and packs stay in their approved scope. |

One field name is not sufficient. A pool member is a nested tmsh block, a REST subcollection, and a part of a declaration whose write affects the whole application. The Declarative API gave different results for create, replace, delete and readback. Route discovery and schema extraction qualify only discovery and candidate mappings. Coverage of a live write needs evidence for that operation. The Declarative API driver of BIG-IP is not an external AS3 deployer.

### Coverage by operation

`describe` and the generated reference show three measures separately. The evidence for a measure has a key that contains the catalogue ID, the pack version and the BIG-IP build. If the driver and the operation apply, the key also contains them. The evidence includes its source, its limits and the checks that are missing. A measure counts only the scope that the evidence proves.

| Measure | Evidence | Example |
|---|---|---|
| Observable | The reader identifies the object and keeps the value, even when the content is unfamiliar. | An archive reader keeps a new pool setting as raw text. |
| Understood | Reviewed [types](native-types.md#where-the-types-come-from), references, defaults and comparison rules pass semantic tests. | The pack recognises the ratio of a pool member and normalises the number. |
| Manageable | A specific adaptor and target support the change, the concurrency protection, the verification and a qualified inverse. | An update of the ratio of one pool member is qualified. The removal of a pool member is not qualified. |

- **No proof of write support.** A route, a generated class or a successful read does not prove that a write is possible.
- **Unknown combinations.** A combination that nobody tested is marked as unknown.
- **Limits of a driver.** A field can be understood but not available through a given driver.
- **No inverse.** The reference shows an irreversible operation separately, with the approval that it must have.
- **New fields.** Observations can contain a new field that nobody reviewed. That field does not get typed links or write support.
- **One operation at a time.** If one update is qualified on one build, only the coverage of that operation changes. A different driver, a delete operation and an untested build stay unqualified.

Before a worker runs an operation, it always [examines the capabilities](workspace.md#registration-and-capability-selection) of the actual target again.

### Public and private packs

Some reference data belongs to F5. This repository never contains that data, or anything that is generated from it.

| | Public packs, in this repository | Private packs, in a different location |
|---|---|---|
| Contents | Facts from public documentation | Links and details that only private reference data gives |
| Format | The pack format | The same format. A private pack adds to the public packs. |
| Necessary for the build | Yes | No. The location is an option of the build. |
| Generated bindings | In this repository | Built and stored with the private packs |

The public build must pass without a private pack, and it never reads one. Error messages and test results never include the contents of a private pack.

If a field has no known link, it returns its value as an object path. Its reference page says that there is no documentation for the target. If you add a private pack, the path becomes a link. That changes the type of the field. Thus typed languages treat the result as a different build of the binding. A private pack changes the compiled digest. It does not change the version of a public kind that it does not extend. Only the fields that the pack changes have a different type.

### Licences of the sources

The `tcl-lsp` registry has the AGPL licence, and this repository has the MIT licence. Thus the catalogue that the public build uses does not contain data from that registry.

Before generation, each source must have a record of its origin and its approved scope of distribution. The public generation must fail if an input does not have that record. It must also fail if an input includes restricted material. The public build and its tests must work independently of these sources.

## Native values

Every field uses a type that its language already has, or a type that extends or wraps it. A timeout is a duration, a port is a port and an expiry is a date. [Native types](native-types.md) gives the type for each sort of value, and the rules for values that do not fit.

| Field | Python | Go | Java |
|---|---|---|---|
| Destination | Extends `IPv4Address` and adds `port` | Embeds `netip.AddrPort` | Converts to `InetSocketAddress` |
| Idle timeout | `timedelta`, or a keyword | `time.Duration`, or a keyword | `Duration`, or a keyword |
| Certificate expiry | `datetime` | `time.Time` | `Instant` |
| Load balancing mode | `StrEnum` | String type with constants | Sealed interface |
| Object path | Extends `str` | String type | Record |

## Links

A reference field returns the object that it points to, not the name of that object. Links work across all modules. The [object model](object-model.md) gives the parts that all objects have. It also tells you how to rename and delete objects, and how long they live.

| From | Example |
|---|---|
| LTM | `vs.profiles["/Common/http"]`, `vs.rules[0].data_groups` |
| LTM policy to Advanced WAF | `vs.policies[0].rules["api"].actions[0].waf_policy` |
| AFM | `vs.fw_enforced_policy.rules["web"].rule_list.rules[0].action` |
| APM | `access.access_policy.items["ad"].agents[0].server.domain_controller` |
| GTM | `wide_ip.pools[0].members[0].server_virtual.destination.ip` |
| PEM | `pem_policy.rules["video"].forwarding.endpoint.pool` |
| Network | `self_ip.vlan.interfaces`, `self_ip.traffic_group` |
| CM and sys | `device_group.devices[0].management_ip`, `device.sys.global_settings.hostname` |
| Reverse | `pool.virtuals`, `pool.used_by` |

- **Collections** keep their order. You can get an item by name or by position.
- **Link settings** belong to the [link](application-schema.md#links-with-settings). Examples are the `context` of a profile and the ratio of a GTM pool. `vs.profiles[...]` gives the profile. `vs.links.profiles[...]` gives the link, with its settings and the field that it came from.
- **Families.** `profiles` can hold many kinds. Each item is an instance of its own class, and all items share a `Profile` base. To filter the items, give a class, as in `vs.profiles.of(apm.AccessProfile)`.
- **Parts and code.** Policy rules, access policy items and agents are linked objects. The [code analyser](policy-content.md#irules) finds the links in iRules. Those links have a mark that shows their source.
- **Reverse links** cover only the configuration that was loaded. `used_by` says if that configuration was complete. The library calculates reverse links from the forward links, because the lists on a device can be out of date. For example, the list of virtual servers in a WAF policy can be empty immediately after you attach one.
- **Links in REST responses** are evidence, not the source. Some reads omit the link from a pool member to its node, and in others that link includes the port. The library builds links from the catalogue and the fields of the object.
- **Links from field names** are not reliable. A guess from a name gives links that nobody can confirm, and it misses many real links. In the public packs, links come from public documentation. In the private packs, they start from the references that BIG-IP records. A person reviews both.

### When a link cannot be followed

A link gives the object, or it fails with an error that names the link. An example is `/Common/checkout default_pool -> /Common/gone: not found`. A link never gives an empty value that looks like an answer.

| Reason | Meaning |
|---|---|
| Not configured | The field is not set |
| Not found | The field names an object that does not exist, and the library read [every object that it can refer to](object-model.md#links) |
| Not loaded | The library did not read the object, or this account cannot see it. The error names the `follow` path that loads it. |
| No address | The program asked a hostname for its `ip` |

Ordinary fields have [their own reasons](native-types.md#values-that-do-not-fit). For example, a value does not fit the type of the field.

Because a link fails with a clear error, you do not examine each step, and a chain stays short. If an unset field is normal, ask for the link with `optional`. It gives the empty value of the language only when nothing is configured. For the other reasons, it fails.

```python
vs.default_pool.members["/Common/web1:8443"].destination.ip    # an address, or an error

pool = vs.links.default_pool.optional()    # ltm.Pool or None
```

| Language | A chain |
|---|---|
| Python | `vs.default_pool.members[name].destination.ip` |
| Tcl | `[[[[$vs default_pool] member $name] destination] ip]` |
| Ruby | `vs.default_pool.members.fetch(name).destination.ip` |
| Java | `vs.defaultPool().members().get(name).destination().address()` |
| TypeScript | `vs.defaultPool.members.at(name).destination.ip` |
| C++ | `vs.default_pool().members().at(name).destination().ip()` |
| Go | `pool, err := vs.DefaultPool()`, then `member, err := pool.Member(name)` |
| Rust | `vs.default_pool()?.members().at(name)?.destination().ip()?` |
| C | `bigip_ltm_virtual_default_pool(vs, &pool)` |

When a link fails, every language gives one of two errors of the [taxonomy](errors.md#one-taxonomy), in its [native form](errors.md#built-in-base-types): `NotLoadedError` when the view did not load the link, and `NotFoundError`, with the reason of `Target::Missing`, when its target is absent. Go returns them from each step, Rust as a `Result`, and C as a status.

- **Go** examines each step, as other Go code does. A link returns the object and an error. Fields of an object return plain values. To test the reason, use `errors.Is(err, bigip.ErrNotFound)` or `errors.Is(err, bigip.ErrNotLoaded)`.
- **Lookups** by name obey the same rule. Each language also keeps its usual form for an entry that can be absent. Examples are `members.get(name)` in Python and Rust, and `find` in Java.
- **Loops** over more than one link fail before the first item if a link cannot be followed. `vs.links.profiles` lists every link with its path and state, and never fails.
- **Ordinary fields** that are not set return the empty value of the language. In Go that value can look like a real zero, so `IsSet` shows the difference.
- **Printed or logged objects** never cause an error. In Python, the error of a link is not an `AttributeError`, so `hasattr` cannot hide a broken link.

The library never guesses the kind of an object that was not found. A saved configuration frequently omits the profiles and monitors that BIG-IP supplies. The catalogue lists them by version, so you can still follow those links.

### Links between devices

A GTM pool member names a virtual server of a GTM server. That step stays in GTM. To continue to the LTM virtual server, you must have an estate that includes the LTM device. The estate must also have the address translation between the two, because the GTM address can be a public address.

`virtual` returns a match only when the evidence identifies one listener. If it does not, `virtual` returns the candidates and the reason.

## How to read and follow links

If each property is a separate read of the device, five links can come from five different revisions. Thus the load is separate from the navigation:

```python
view = device.load("ltm/virtual", follow=["default-pool.members", "profiles"])
view.ltm.virtuals["/Common/checkout"].default_pool.members[0].destination.ip
```

- A **view** is an immutable set of objects with their revisions. When you follow links in a view, there is no input or output. Thus Go does not use a `context`, and JavaScript does not use `await`.
- If you want to follow links or make changes, use `load`. For a single object, give `load` a `name`.
- To go further, use `device.extend(view, follow=["rules"])`. It reads the missing part and returns a new view. The old view does not change.
- A view never reads more objects by itself. A simple link must not wait, fail or return a newer revision than the objects around it.
- `load` reads related objects in groups and reports the objects that changed during the read.
- An archive is an immutable view with explicit coverage. A scope is complete only when the archive and the reader cover all the necessary kinds and references in that scope.
- Objects in a view are read-only. [Make changes](#how-to-make-changes) in a draft.

Every configuration object has a `generation` number. One counter for the full device supplies these numbers. After the load, the library reads the numbers again. If a number changed, or if an object was added or removed, the library must read that part again. WAF policies do not have this number, so the library compares their version and their last update time.

C has no methods, so it uses generated accessor functions. The view owns the results of these functions and releases them when it is released.

## How to make changes

There are two ways to start. Both use the same fields and values:

- **Describe an application** with specs, when you define the objects.
- **Change the objects that exist** with a [draft](object-model.md#changes-to-objects) of a view.

Every kind that the library can manage has a **spec** class, which is generated from the same fields. A spec describes the result that you want. It accepts the same native values that a read returns. Where there is a link, it accepts an object or another spec.

```python
backend = ltm.PoolSpec(members={
    "web1": ltm.PoolMemberSpec(destination=ltm.Destination(ip_address("10.3.29.10"), port=8443)),
})
entry = ltm.VirtualSpec(
    destination=ltm.Destination(ip_address("10.2.0.10"), port=443),
    default_pool=backend,
    profiles=[view.ltm.profiles["/Common/http"]],
)

app = Application("checkout", owner="payments")
app.add("backend", backend, role="edge")
app.add("entry", entry, role="edge")
plan = estate.plan(app)
```

To change objects that exist on a device, open a [transaction](layers.md#edit-through-the-transaction) of the device:

```python
with device.transaction() as tx:
    edit = tx.edit(vs)
    edit.default_pool = view.ltm.pools["/Common/green"]
    edit.clear_description()                       # clear it

    pool = tx.edit(view.ltm.pools["/Common/blue"])
    pool.members["/Common/web1:8443"].ratio = 5    # change one member
    del pool.members["/Common/web2:8443"]          # remove one, leave the rest alone

    tx.load()
    preview = tx.preview()
    outcome = tx.commit()
```

The same transaction can also [rename, delete and add objects](object-model.md#changes-to-objects), so one preview covers all the changes. A transaction covers one device. For more than one device, an [estate transaction](layers.md#estate-transactions) edits each one. Offline, `view.draft()` of an archive takes the same edits, and `draft.preview()` gives the same preview without a write.

A spec never writes to a device. It becomes an [application document](application-schema.md#application-document), so code and YAML share one validator and one planner, and `estate.plan` compiles documents, never drafts. A component [covers only the fields that it lists](application-schema.md#fields-left-out). The same content gives the same digest. Nothing changes on a device until the plan is [approved and run](planning.md#how-the-planner-compiles-a-plan). A transaction writes only when the program calls `commit`.

- **Only the fields that you set.** An edit holds only the fields and entries that you changed. It [does not change](application-schema.md#fields-left-out) the other parts of the object. The object that you read stays the same.
- **Set, cleared or untouched.** These are three different states in every language. Every binding has a generated clear method for each field, and a field that the kind permits to be null takes the sentinel `ExplicitNull`. An assignment of `None`, `nil` or `null` is refused, so it cannot mean two things. Thus zero and empty text are ordinary values.
- **Old edits.** A draft keeps the values that it started from. If one of those fields is different when you preview, the preview reports a conflict and shows both values.
- **Ownership.** A draft does not give [ownership](naming.md#ownership). If an application already manages the object, the plan names that application. Then you can change its document instead.
- **Links in a draft** accept objects from the view of the draft and objects that you added to the draft. An object from [another view](object-model.md#identifiers) is an error.
- **Links in a spec** accept another spec in the same application, or an object that you read. The spec keeps the [native key](naming.md#identity) of that object, so the object can come from any view. The application borrows the object, so the plan does not change it.
- **Values that are resolved later.** `allocate`, `select`, `parameter` and `secret` are functions that return the [related value](application-schema.md#values). A secret field accepts only a secret reference, never text.

| Language | Change a pool and clear a description |
|---|---|
| Python | `edit.default_pool = green; edit.clear_description()` |
| Ruby | `edit.default_pool = green; edit.clear_description` |
| TypeScript | `edit.defaultPool = green; edit.clearDescription()` |
| Tcl | `$edit configure -default_pool $green; $edit clear -description` |
| Go | `vs.Edit(tx).SetDefaultPool(green).ClearDescription()` |
| Java | `var e = tx.edit(vs); e.setDefaultPool(green); e.clearDescription();` |
| Rust | `tx.edit(&vs, \|v\| { v.set_default_pool(green); v.clear_description(); })?` |
| C++ | `auto e = tx.edit(vs); e.set_default_pool(green); e.clear_description();` |
| C | `bigip_ltm_virtual_set_default_pool(tx, vs, green)`, then `bigip_ltm_virtual_clear_description(tx, vs)` |

The first four rows start with `edit = tx.edit(vs)`, or `set edit [$tx edit $vs]` in Tcl. In Go, you give the transaction to the object, because Go methods cannot be generic. The transaction keeps the first error, and `tx.Check()` returns it. Each language has one form: setters and clears, as above. An offline draft has the same edit calls.

An object of the wrong kind is an error from the compiler or type checker. An example is a virtual server in the place of a pool. Ruby, Tcl and plain JavaScript report this error when you set the field. An incorrect field name is also an error in every language.

### Slots from another pack

A pack can [add a slot](application-schema.md#references-and-slots) to a kind of another pack. The binding for that kind can exist without the new slot, so these slots use typed keys:

```python
vs.slots[apm.access]                  # apm.AccessProfile
edit.slots[apm.access] = login        # only an access profile is accepted
```

The key carries both types, so the binding examines the value as it does for any other field. In a compiled language, a supplied class cannot get new methods. Typed keys also work there, for the pack of a customer.

## What is generated

| Part | Generated or written |
|---|---|
| Classes, fields, links, enumerations and docstrings for every kind in the catalogue | Generated |
| Spec classes and typed slots, for kinds that the library can manage | Generated |
| Operation names, inputs, results and errors | Generated |
| [Value types](native-types.md), collections, views and error handling | Written one time for each language |
| Convenience methods, such as a method that samples iRule timing | Written, and attached to the generated class |
| Normalisation, locks, comparison and rollback | Rust only. The catalogue names the routine to use. |
| Examples | Written, and compared with shared expected results |

The generators make classes for every kind, which includes kinds that the library can only observe. A link is useful only if it leads to a typed object. Each class says if you can read the kind, manage it or only refer to it. A module can have observe-only classes before a person reviews all its links. The reference shows the links without a review.

- **Packages.** There is one namespace for each module, and the binding loads it on first use. This keeps the load time short. Dynamic languages build classes from the compiled catalogue and include generated type stubs. Compiled languages include generated source.
- **Go package.** Go uses one package for every module, with names such as `LtmPool`. The reason is that modules link to each other in cycles, and Go packages cannot. Kinds that a program does not use add nothing to the program.
- **Names.** The names of the runtime types are reserved. BIG-IP has kinds with the names `link` and `device`, which conflict with them. If a BIG-IP field has the name of a binding member, such as `name` or `parent`, it gets the suffix `_value`. Reserved words obey the convention of each language, such as `class_` in Python.
- **Name conflicts.** The generators compare names without case or underscores, and include the internal names of the runtime. If a conflict remains, the build fails.
- **Compatibility.** A public name changes only in a major release. The old name stays as a deprecated alias for one major version.
- **Customer packs.** Dynamic bindings load them at run time. For compiled languages, the generator is a command that takes a pack and writes source. Every binding also has a generic object and a `describe` operation, for kinds that it was not built with.
- **Generated files.** This repository contains the binding source that is built from the public packs. The reason is that Go modules are installed from the repository.

## Guarantees

- **Same values.** Every binding returns the same value for the same path, with its own types.
- **Native types.** The standard library of each language accepts every sort of value from its binding. [No type loses a part](native-types.md#what-a-type-of-our-own-must-do) when you copy, compare or save it.
- **Type checks.** The type check rejects a link to the wrong kind and an incorrect field name. In Go, it also rejects an ignored error.
- **Failed links.** Each reason gives the same error details in every binding. No binding reports a broken link as empty.
- **Same document.** The same edit gives the same application document in every language. This applies when you set or clear a field, or do not change it. It also applies when you add, change or remove a map entry.
