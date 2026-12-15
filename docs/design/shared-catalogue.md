# Shared catalogue and native wrappers

**Proposed design** · [Workspace](workspace.md) · [Object model](object-model.md) · [Native types](native-types.md) · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Naming and ownership](naming.md) · [Planning rules](planning.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

Each fact about BIG-IP is written once. The application schema, library, wrappers and manuals are generated from it. Every wrapper then offers the same objects, using the types of its own language, with links that can be followed from any object to the next. Changes are written with the same types.

```python
vs = estate.device("east-ltm").ltm.virtuals["/Common/checkout"]

vs.default_pool.members["/Common/web1:8443"].destination.ip    # ipaddress.IPv4Address
vs.destination in ipaddress.ip_network("10.2.0.0/16")          # True
cert.expiration_date - datetime.now(UTC)                       # timedelta
```

## Why share it

The field name `member_endpoints` is typed by hand in 22 files. Copies have drifted:

- Seven of the 18 binding operations are missing from the protocol reference.
- The tmsh manual omits `member_endpoints`, although the tmsh tests read it.
- `pool.members` returns endpoints in Python, but member objects in Tcl, Go and JavaScript. Java returns a virtual's pool as a string.

## Sources

| Fact | Written in | Generated from it |
|---|---|---|
| Kinds, fields, types, links, versions | [Pack](application-schema.md#module-packs) data files | JSON Schema, Rust types, wrapper classes, reference pages |
| Field descriptions | Beside the field in the pack | Manuals, docstrings, editor help |
| Operations, inputs, results and errors | Rust types and their doc comments | Protocol reference, wrapper request and result types |
| Guides and examples | By hand, linked by ID | Links and coverage |

The pack sources have three layers.

1. **Captured.** Route lists, property tables and device captures, each with its BIG-IP version and origin. Never edited.
2. **Reviewed.** What a person adds or corrects: links, value types, names, descriptions and field classes.
3. **Compiled.** One normalised catalogue with a digest. Every generator reads this file and nothing else.

The build fails if two captured sources disagree and no reviewed entry settles it. When a new BIG-IP version is captured, the build lists what changed and what still needs review.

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

One object can appear under several tmsh paths. `net vlan` and `net fdb vlan` show the same VLAN, and an address list appears under three. The catalogue names one primary kind and lists the others as aliases, so a link never leads to two objects.

Every item has one ID, such as `ltm/virtual#default-pool`. Errors, manuals, tests and coverage all use it. The same field name is used in application documents and wrappers. Each language changes only its case, as in `default_pool`, `defaultPool` or `DefaultPool`.

### Coverage by operation

Report three measures separately in `describe`, the generated reference and CI. Key evidence by catalogue ID, pack version, BIG-IP build and, where applicable, driver and operation. Include the evidence source, limitations and any missing checks. Count only the scope proved by the evidence.

| Measure | Evidence | Example |
|---|---|---|
| Observable | The reader identifies the object and preserves the value, including unfamiliar content. | An archive reader preserves a new pool setting as raw text. |
| Understood | Reviewed [types](native-types.md#where-the-types-come-from), references, defaults and comparison rules pass semantic tests. | The pack recognises a member ratio and normalises its numeric representation. |
| Manageable | A specific adapter and target support the change, concurrency protection, verification and qualified inverse. | Updating one member ratio is qualified. Removing a member remains unqualified. |

A route, generated class or successful read alone proves no write support. Mark untested combinations unknown. An understood field may still be unavailable through a given driver. Report an irreversible operation separately with its required approval. The worker always [rechecks capabilities](workspace.md#registration-and-capability-selection) for the actual target before execution.

### Public and private packs

Some reference data belongs to F5. It is never published in this repository, and neither is anything generated from it.

| | Public packs, in this repository | Private packs, kept elsewhere |
|---|---|---|
| Contents | Facts from public documentation | Links and details known only from private reference data |
| Format | The pack format | The same format, adding to the public packs |
| Needed to build | Yes | No. The build takes their location as an option. |
| Generated wrappers | Committed here | Built and kept with the private packs |

The public build must pass without any private pack. CI here never reads one, and error messages and test results never include its contents.

A field with no known link returns its value as an object path. Its reference page says that the target is not documented. Adding a private pack turns the path into a link. That changes the field's type, so typed languages treat it as a different build of the wrapper.

## Native values

Every field uses a type its language already has, or one that extends or wraps it. A timeout is a duration, a port is a port and an expiry is a date. [Native types](native-types.md) lists the type for each kind of value, and the rules for values that do not fit.

| Field | Python | Go | Java |
|---|---|---|---|
| Destination | Extends `IPv4Address`, adding `port` | Embeds `netip.AddrPort` | Converts to `InetSocketAddress` |
| Idle timeout | `timedelta`, or a keyword | `time.Duration`, or a keyword | `Duration`, or a keyword |
| Certificate expiry | `datetime` | `time.Time` | `Instant` |
| Load balancing method | `StrEnum` | String type with constants | Sealed interface |
| Object path | Extends `str` | String type | Record |

## Links

A reference field returns the object it points to, not its name. Links work across all modules. The [object model](object-model.md) covers what every object has in common, renaming, deletion and lifetimes.

| From | Example |
|---|---|
| LTM | `vs.profiles["/Common/http"]`, `vs.rules[0].data_groups` |
| LTM policy to AWAF | `vs.policies[0].rules["api"].actions[0].waf_policy` |
| AFM | `vs.fw_enforced_policy.rules["web"].rule_list.rules[0].action` |
| APM | `access.access_policy.items["ad"].agents[0].server.domain_controller` |
| GTM | `wide_ip.pools[0].members[0].server_virtual.destination.ip` |
| PEM | `pem_policy.rules["video"].forwarding.endpoint.pool` |
| Network | `self_ip.vlan.interfaces`, `self_ip.traffic_group` |
| CM and sys | `device_group.devices[0].management_ip`, `device.sys.global_settings.hostname` |
| Reverse | `pool.virtuals`, `pool.used_by` |

- **Collections** keep their order. Index them by name or position.
- **Link settings**, such as a profile's `context` or a GTM pool's ratio, belong to the [link](application-schema.md#links-with-settings). `vs.profiles[...]` gives the profile. `vs.links.profiles[...]` gives the link, with its settings and the field it came from.
- **Families.** `profiles` can hold many kinds. Each item is an instance of its own class, and all share a `Profile` base. Filter with a class, as in `vs.profiles.of(apm.AccessProfile)`.
- **Parts and code.** Policy rules, access policy items and agents are linked objects. Links found inside iRules come from the [code analyser](policy-content.md#irules) and are marked as such.
- **Reverse links** cover only the configuration that was loaded. `used_by` says whether that was complete. Calculate them from the forward links. A WAF policy's own list of virtuals was still empty just after one was attached.
- **Links in REST responses** are evidence, not the source. The link from a pool member to its node is missing from some reads, and in others it includes the port. Build links from the catalogue and the object's own fields.

### When a link cannot be followed

A link either gives the object or fails with an error that names the link, such as `/Common/checkout default_pool -> /Common/gone: not found`. It never gives an empty value that looks like an answer.

| Reason | Meaning |
|---|---|
| Not configured | The field is not set |
| Not found | It names an object that does not exist, and [everything it could have been](object-model.md#links) was read |
| Not loaded | It was not read, or this account cannot see it. The error names the `follow` path that would load it. |
| No address | `ip` was asked of a hostname |

Ordinary fields have [their own reasons](native-types.md#values-that-do-not-fit), such as a value that does not fit the field's type.

This keeps a chain short, because no step has to be checked. When an unset field is normal, ask for the link with `optional`. It gives the language's empty value only when nothing is configured, and still fails for the other reasons.

```python
vs.default_pool.members["/Common/web1:8443"].destination.ip    # an address, or an error

pool = vs.links.default_pool.optional()    # ltm.Pool or None
```

| Language | A chain | When a link fails |
|---|---|---|
| Python | `vs.default_pool.members[name].destination.ip` | Raises a `LookupError`, as a missing key does |
| Tcl | `[[[[$vs default_pool] member $name] destination] ip]` | Error code `BIGIP LINK` and the reason, for `try` and `trap` |
| Ruby | `vs.default_pool.members.fetch(name).destination.ip` | Raises a `KeyError` |
| Java | `vs.defaultPool().members().get(name).destination().address()` | Throws a `NoSuchElementException` |
| TypeScript | `vs.defaultPool.members.at(name).destination.ip` | Throws a `LinkError` with a `reason` |
| C++ | `vs.default_pool().members().at(name).destination().ip()` | Throws a `std::out_of_range` |
| Go | `pool, err := vs.DefaultPool()`, then `member, err := pool.Member(name)` | Each step returns an error |
| Rust | `vs.default_pool()?.members().at(name)?.destination().ip()?` | Each step returns a `Result` |
| C | `bigip_ltm_virtual_default_pool(vs, &pool)` | Returns a status |

- **Go** checks each step, as other Go code does. A link returns the object and an error. Fields of an object return plain values. Test the reason with `errors.Is(err, bigip.ErrNotConfigured)`.
- **Lookups** by name follow the same rule. Each language also keeps its usual form for an entry that may be absent, such as `members.get(name)` in Python and Rust or `find` in Java.
- **Loops** over several links fail before the first item if any link cannot be followed. `vs.links.profiles` lists every link with its path and state, and never fails.
- **Ordinary fields** that are not set return the language's empty value. In Go that can look like a real zero, so `IsSet` tells them apart.
- **Printing** or logging an object never fails. In Python, the error is not an `AttributeError`, so `hasattr` cannot hide a broken link.

Never guess the kind of an object that was not found. Profiles and monitors supplied with BIG-IP are often absent from a saved configuration. The catalogue lists them by version, so those links can still be followed.

### Links between devices

A GTM pool member names a virtual under a GTM server. That step stays within GTM. Moving on to the LTM virtual needs an estate that includes the LTM device. It also needs any address translation in between, because the GTM address can be a public one. `virtual` returns a match only when the evidence identifies one listener. Otherwise it returns the candidates and the reason.

## Reading and following links

Today, each property is a separate device read. Following five links could take five reads of five different revisions. Separate loading from navigation:

```python
view = device.load("ltm/virtual", follow=["default-pool.members", "profiles"])
view.ltm.virtuals["/Common/checkout"].default_pool.members[0].destination.ip
```

- A **view** is an immutable set of objects with their revisions. Following links inside it does no input or output. Go needs no `context`, and JavaScript needs no `await`.
- Use `load` whenever you want to follow links or make changes. Give it a `name` for a single object.
- To go further, `device.extend(view, follow=["rules"])` reads what is missing and returns a new view. The old one does not change. No view reads more by itself, because then a simple link could wait, fail or return a newer revision than its neighbours.
- `load` fetches related objects in groups and reports any that changed during the read. Every configuration object carries a `generation` number from one counter for the whole device. Read the numbers again after loading. A new number, or an added or missing object, means that part must be read again. WAF policies have no such number, so compare their version and last update time.
- An archive is an immutable view with explicit coverage. Only treat a scope as complete when the archive and reader cover all required kinds and references in that scope.
- Objects in a view are read-only. [Make changes](#making-changes) in a draft.

C has no methods, so it uses generated accessor functions. Their results are borrowed from the view and released with it.

## Making changes

There are two starting points, and both use the same fields and values:

- **Describe an application** with specs, when the objects are yours to define.
- **Change what is there** with a [draft](object-model.md#changing-objects) of a view.

Every kind that can be managed has a **spec** class, generated from the same fields. A spec describes what you want. It accepts the same native values that reading returns, and objects or other specs wherever there is a link.

```python
backend = ltm.PoolSpec(members={
    "web1": ltm.PoolMemberSpec(destination=(ip_address("10.3.29.10"), 8443)),
})
entry = ltm.VirtualSpec(
    destination=(ip_address("10.2.0.10"), 443),
    default_pool=backend,
    profiles=[view.ltm.profiles["/Common/http"]],
)

app = Application("checkout", owner="payments")
app.add("backend", backend, role="edge")
app.add("entry", entry, role="edge")
plan = estate.plan(app)
```

To change existing objects, start a draft from the view that you read:

```python
draft = view.draft()

edit = draft.edit(vs)
edit.default_pool = view.ltm.pools["/Common/green"]
edit.description = None                    # clear it

pool = draft.edit(view.ltm.pools["/Common/blue"])
pool.members["/Common/web1:8443"].ratio = 5    # change one member
del pool.members["/Common/web2:8443"]          # remove one, leave the rest alone

plan = estate.plan(draft)
```

The same draft can also [rename, delete and add objects](object-model.md#changing-objects), so one plan covers them all. A draft covers one device. Give `estate.plan` a list for several. A script with no estate passes it to [`device.prepare`](api/adapter.md#one-pool-without-an-estate) instead.

Neither a spec nor a draft ever writes to a device. Both become an [application document](application-schema.md#application-document), so code and YAML share one validator and one planner. Each edit becomes a component that [covers only what it lists](application-schema.md#fields-left-out). The same content gives the same digest. Nothing changes until the plan is [approved and run](planning.md#compiling-a-plan).

- **Only what you set.** An edit holds just the fields and entries you touched. Everything else on the object is [left alone](application-schema.md#fields-left-out). The object you read does not change.
- **Set, cleared or untouched.** These are three different things in every language. C, Go, Rust, Java and C++ have a clear method for each field, so zero and empty text remain ordinary values.
- **Stale edits.** A draft remembers the values it started from. If one of those fields has changed by the time of planning, the plan reports a conflict and shows both values.
- **Ownership.** A draft does not grant [ownership](naming.md#ownership). If an application already manages the object, the plan names it, so that its document can be changed instead.
- **Links in a draft** accept objects from its own view and objects added to it. Anything from [another view](object-model.md#identifiers) is an error.
- **Links in a spec** accept another spec in the same application, or an object you read. The spec keeps that object's [native key](naming.md#identity), so it does not matter which view it came from. The object is borrowed, so the plan does not change it.
- **Values worked out later.** `allocate`, `select`, `parameter` and `secret` are functions that return the [matching value](application-schema.md#values). A secret field accepts only a secret reference, never text.

| Language | Change a pool and clear a description |
|---|---|
| Python | `edit.default_pool = green; edit.description = None` |
| Ruby | `edit.default_pool = green; edit.description = nil` |
| TypeScript | `edit.defaultPool = green; edit.description = null` |
| Tcl | `$edit configure -default_pool $green; $edit clear -description` |
| Go | `vs.Edit(draft).SetDefaultPool(green).ClearDescription()` |
| Java | `draft.edit(vs).defaultPool(green).clearDescription()` |
| Rust | `draft.edit(vs)?.default_pool(green)?.clear_description()` |
| C++ | `draft.edit(vs).default_pool(green).clear_description()` |
| C | `bigip_ltm_virtual_set_default_pool(draft, vs, green)`, then `bigip_ltm_virtual_clear_description(draft, vs)` |

The first four rows start with `edit = draft.edit(vs)`, or `set edit [$draft edit $vs]` in Tcl. Go passes the draft to the object, because its methods cannot be generic. It keeps the first error, and `draft.Check()` returns it.

Passing the wrong kind, such as a virtual where a pool belongs, is an error from the compiler or type checker. Ruby, Tcl and plain JavaScript report it when the field is set. A misspelt field is also an error in every language.

### Slots from another pack

A pack can [add a slot](application-schema.md#references-and-slots) to another pack's kind. The wrapper for that kind may have been built without it, so these slots use typed keys:

```python
vs.slots[apm.access]                  # apm.AccessProfile
edit.slots[apm.access] = login        # only an access profile is accepted
```

The key carries both types, so this is checked like any other field. It also works for a customer's pack in a compiled language, where a supplied class cannot gain new methods.

## What is generated

| Part | Generated or written |
|---|---|
| Classes, fields, links, enumerations and docstrings for every kind in the catalogue | Generated |
| Spec classes and typed slots, for kinds that can be managed | Generated |
| Operation names, inputs, results and errors | Generated |
| [Value types](native-types.md), collections, views and error handling | Written once for each language |
| Convenience methods, such as sampling iRule timing | Written, and attached to the generated class |
| Normalisation, locking, comparison and rollback | Rust only. The catalogue names the routine to use. |
| Examples | Written, and checked against shared expected results |

Generate classes for every kind, including those that can only be observed. A link is useful only if it leads to something typed. Each class states whether its kind can be read, managed or only referenced.

- **Packaging.** Use one namespace per module, loaded on first use. Dynamic languages build classes from the compiled catalogue and ship generated type stubs. Compiled languages ship generated source. Go uses one package for every module, with names such as `LtmPool`, because modules link to each other in cycles and Go packages cannot.
- **Names.** Reserve the names of the runtime's own types. BIG-IP has kinds called `link` and `device`, which would otherwise collide with them. A BIG-IP field that matches a wrapper's own member, such as `name` or `parent`, gains the suffix `_value`. Reserved words follow each language's convention, such as `class_` in Python. Compare names without case or underscores, and include the runtime's internal names. Any collision left over fails the build.
- **Compatibility.** A public name changes only in a major release. The old name stays as a deprecated alias for one major version.
- **Customer packs.** Dynamic wrappers load them at run time. For compiled languages, the generator is a command that takes a pack and writes source. Every wrapper also has a generic object and a `describe` operation for kinds it was not built with.
- **Generated files.** Commit wrapper source built from the public packs, because Go modules are installed from the repository. Build manuals in CI. CI regenerates everything and fails if a committed file differs.

## Evidence from a prototype

A throwaway generator read the existing REST property metadata and the object registry in `tcl-lsp`.

| Check | Result |
|---|---|
| Kinds | 1,050 in 20 modules, with about 12,900 fields and links |
| Python size | 15,000 lines of classes and 27,000 lines of type stubs |
| Python load time | 25 ms for LTM. 63 ms more for every other module. |
| Tcl | All 1,050 TclOO classes built in 19 ms from the same catalogue, or on demand |
| Links followed in sample configuration | Virtual to pool member address, firewall rule, LTM policy to WAF policy, access policy to directory server, Wide IP to server virtual, device group to device, self IP to VLAN |

Links inferred from field names proved unreliable. Most could not be confirmed, and many real links were missing. In the public packs, take links from public documentation. In the private packs, start from the references that BIG-IP itself records. Review both.

The approach was also checked on a BIG-IP 21.1 lab device with LTM, GTM, APM and Advanced WAF. The whole configuration loaded in seconds, and links between modules led to typed objects, including `vs.default_pool.members["..."].destination.ip`. AFM and PEM, accounts that can see only some partitions, and access policies with macros have not been tested on a device.

The rules for failed links and for changes were tested separately. Go, Rust and Java compiled classes for all 1,050 kinds, with their links and specs. A first Go build took 15 seconds, and kinds that a program does not use add nothing to it. Python type stubs for every kind passed a strict check. Each of these rejected a link to the wrong kind. Tcl, Ruby, JavaScript and C++ ran the same cases on a small hand-written sample. TypeScript and C have since followed working and broken links for the [object model](object-model.md#evidence-from-a-prototype), but only C has tested changes. The Go test used an earlier form with two types for each kind. All of these used an earlier way to start an edit. The present form, through a draft, was tried in all nine languages on a few objects.

## Order of work

Items 1 and 2 belong to the first step of the [workspace plan](workspace.md#order-of-work), item 3 to its consumer step, and item 4 runs alongside new modules.

1. Define the catalogue format, value types and link states. Review LTM virtual, pool, node, monitor and self IP.
2. Generate Rust, Python and Tcl. Prove `vs.default_pool.members[...].destination.ip` from an archive, REST and tmsh. Prove that one edit gives the same application document from each language.
3. Generate Go, Java and TypeScript, then the remaining wrappers. Remove the handwritten field lists and classes.
4. Review links one module at a time: APM, AFM, GTM, net and CM, PEM, sys, then Advanced WAF. Release observe-only classes for a module before its links are complete, and show which are unreviewed.

## Checks

- **Coverage.** A new unreviewed field can appear in observations without gaining typed links or write support. Qualifying one update on one build changes only that operation's coverage. Verify that a different driver, delete operation or untested build remains unqualified.
- **Same result everywhere.** One file lists paths and expected values for a sample estate. Every wrapper must return the same value for each path, using its own types.
- **Native types.** Each wrapper passes every kind of value to its own standard library, and [no type loses a part](native-types.md#checks) when it is copied, compared or saved.
- **Type checking.** Every example in these pages compiles or passes a strict type checker as written. A second set of examples must be rejected, including a link to the wrong kind, a misspelt field and an ignored error in Go.
- **Failed links.** Each reason gives the same error details in every wrapper. No wrapper reports a broken link as empty.
- **Same document everywhere.** One file lists edits and the document each must produce. It covers setting, clearing and leaving a field, and adding, changing and removing a map entry.
- **Every link.** Load every sample configuration and a lab device, and follow every link. Each must give an object, an empty value or a stated reason.
- **Links nobody declared.** In the same data, find values that name an existing object but have no link in the catalogue.
- **One edit.** Adding a field to a pack updates the schema, library, wrappers and manuals with no other handwritten change. New device behaviour still needs driver code.

## Open decision

The `tcl-lsp` registry uses the AGPL and this repository uses the MIT licence. Keep registry imports outside the public build while the choice between separate distribution and relicensing remains open. Record provenance and approved distribution scope for each source before generation. Public generation must fail if an input lacks that review or includes restricted material. The public build and its tests must work independently.
