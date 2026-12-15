# Object model

**Design, [partly built](#what-has-been-built)** · [Shared catalogue](shared-catalogue.md) · [Native types](native-types.md) · [Naming and ownership](naming.md) · [Workspace](workspace.md) · [Public API](api/README.md)

Every BIG-IP object has one common form: a kind, usually a name, and links to other objects. The same model sits under the parsers, drivers, planner and every wrapper. A link points to the object, not to its name, so a rename reaches every user of it.

```python
pool = view.ltm.virtuals["/Common/checkout"].default_pool

pool.kind          # "ltm pool"
pool.name          # "/Common/web"
for use in pool.used_by:
    print(use.object, use.field)    # ltm virtual /Common/checkout default_pool
```

Three words have one meaning on every page:

| Word | Meaning |
|---|---|
| Device | A live BIG-IP, or an archive, that can be [read](api/adapter.md) |
| View | The objects that one load returned. It never changes. |
| [Draft](#changing-objects) | Changes to one view. It is the only way to change anything. |

## Where it lives

The model belongs in the [bigip-conf-tree-rs](https://github.com/bitwisecook/bigip-conf-tree-rs) repository, which already holds the typed objects, the value types and a reference graph. Put it in a small package of its own there, called `bigip-object`.

- `bigip-object` holds kinds, names, references, links, graphs and drafts, plus the value types that are in `bigip-conf-tree` today. It uses only the Rust standard library.
- `bigip-conf-tree` depends on it and fills it from configuration text. It also needs the Tcl parser and registry, which are large and [licensed differently](shared-catalogue.md#open-decision). Nothing else should need them just to name a pool.
- This repository depends on `bigip-object` and never defines a second object, kind or path type.

## What an object is

| Part | Rule |
|---|---|
| `kind` | What it is, such as `ltm virtual` or `ltm profile http2`. It prints as tmsh writes it. The form `ltm/virtual`, used in files and catalogue IDs, means the same. |
| `name` | The full name. It can be absent. |
| `ref` | The kind, name and parent as one small value |
| `parent` | The object it is part of, such as the pool of a pool member |
| `links` | What it uses |
| `used_by` | What uses it |

**It is called `kind` because `type` is taken.** About 80 kinds have a BIG-IP field called `type`, such as a data group's. None has one called `kind`.

**Kinds are open.** A kind that the wrapper was not built with gives a generic object with the same parts. Aliases such as `net fdb vlan` and `net vlan` are one kind, chosen by the catalogue. Equal names never prove that two objects are the same.

**Names come in three forms.**

| Form | Example | How common on a lab device |
|---|---|---|
| A path | `ltm pool /Common/web` | 317 kinds |
| A bare name, outside any partition | `sys db log.level`, `net interface 1.1` | 16 kinds |
| No name, because there is only one | `sys global-settings` | 76 kinds |

**A name can repeat.** In a few kinds that nobody has described yet, BIG-IP lists several objects with the same name. They become one object that can be read and linked to. It cannot be renamed, moved or deleted, because nothing says which one is meant.

An object with no name gives the language's empty value. Never invent one, and never use an empty string in data to mean "no name". Names can hold spaces, colons, `%` and other punctuation, so no separator is safe when splitting them.

**The name alone is not the identity.** One name was used by six kinds on the same device. A reference always includes the kind.

## Identifiers

| Identifier | What it is | Lasts for | Use it for |
|---|---|---|---|
| `NodeId` | Position in a view's graph | That view and its drafts | Links inside the graph. Never shown or saved. |
| `ObjectRef` | Kind, name and parent | Until the object is renamed | Map keys, logs, messages, finding the object again |
| [Native key](naming.md#identity) | An `ObjectRef` and the authority it is on | Until the object is renamed | Plans, claims, journals, links between devices |
| [Logical ID](naming.md#identity) | The application's name for a part | The life of the resource | Application documents and ownership |

`NodeId` is what makes a rename simple. Links hold it, so they do not change when a name does. It means nothing outside its graph. The same number in another view is a different object, and nothing about the number shows it.

So no wrapper function takes or returns a `NodeId`. Programs pass objects, and an object remembers its view. In Rust, positions appear only in the `graph` module, for packages that build on the model. A wrapper also exchanges them with its own copy of the Rust library, in [one private message](#how-a-wrapper-calls-the-model). A view or draft refuses an object from any other view, with an error that says so. To use an object with a newer view, find it there with `view.get(pool.ref)`. An object added to a draft works only in that draft.

BIG-IP gives no permanent ID that works for every kind. If someone renames an object on the device, the next read shows one object gone and another created. Only a [name binding](naming.md#identity) and a person can say that they are the same. If a kind does have an ID, test that it survives a rename before relying on it.

The [public API](api/README.md#common-records) already uses `Ref<T>` for stored content, so this type is `ObjectRef` everywhere.

## Names, folders and partitions

**Inside the model every name is full.** On the lab device, all but one of 8,218 reference values were full paths. The other was a partition, which has a bare name. Short names come from people, tmsh sessions and iRules. Resolve them once, as they enter.

| Source of a short name | Looked up from |
|---|---|
| tmsh | The session's current folder. A driver sets this itself and never relies on the default. |
| A person or an application document | A folder that the call or document states |
| An iRule | The folder of each virtual that uses it, and not the iRule's own |

Look in that folder, then in `/Common`, and nowhere else. If neither has it, the link is *not found*. Never search other partitions for a similar ending.

**A short name in an iRule can mean several objects.** BIG-IP looks in the virtual's folder, then at the top of that partition, then in `/Common`. F5's public pages do not say so. It was [tested on a device](#what-a-device-showed). So one iRule in `/Common` can use a different pool for each virtual. If the first match is deleted, BIG-IP allows it and the iRule silently uses the next one. Count every match as a use. Until a virtual uses the iRule, look from the iRule's own folder.

**The same short name in two folders is two objects.** `/East/web` and `/West/web` are not equal and never match by accident. To compare tenants on purpose, ask for names relative to a folder:

```python
east = {o.ref.relative_to("/East"): o for o in view.within("/East")}
west = {o.ref.relative_to("/West"): o for o in view.within("/West")}
```

**An object can use its own partition and `/Common`.** F5 documents that [an object in `/Common` cannot refer to another partition](https://techdocs.f5.com/en-us/bigip-21-1-0/big-ip-systems-user-account-administration/administrative-partitions.html), and that iRules are exempt.

- Moving a virtual to `/Common` fails if its pool stays behind. Moving the pool to `/Common` works. Check every link after a change, in both directions.
- An iRule can name a pool in any partition, but a virtual can use only an iRule in its own partition or `/Common`.
- Links between two folders of one partition work, although an [older F5 manual](https://techdocs.f5.com/kb/en-us/products/big-ip_ltm/manuals/product/bigip-system-folders-administration-11-6-0/1.html) seems to bar them.
- An object in `/Common` can be used from every partition. An account that sees only some partitions can never prove that it is unused.
- A folder also sets the device group and traffic group of what is in it. Moving an object to another folder can change where it is synchronised and how it fails over, so the plan must show that.

**Route domains scope addresses, not names.** `10.0.0.1%5` and `10.0.0.1%2` can coexist, but two virtuals in one folder still need different names. An address without `%` uses the [default route domain of its partition](https://techdocs.f5.com/kb/en-us/products/big-ip_ltm/manuals/product/tmos-routing-administration-13-1-0/9.html), or 0 if it has none. The text alone is therefore ambiguous. Fill in the route domain when the object is loaded, and keep the original text in `raw`. Moving an object between partitions can change its address without changing the text.

## Links

A link records the field it came from, the object it points to and how it was found. The target can be named in several ways, and the catalogue says which applies:

- **By name**, such as a virtual's pool.
- **By number.** `%5` in an address points to the route domain whose `id` is 5. Renaming the route domain does not affect it.
- **By part of a name.** A pool member is named after its node and port, so its name is worked out from the node.
- **In code**, such as a pool named in an iRule.

**A link whose target is missing is kept.** It holds the name, the kinds it could have been and one of two reasons. The rules for [failed links](shared-catalogue.md#when-a-link-cannot-be-followed) then apply.

- *Not found* needs proof. Every kind that the name could belong to was read in full.
- *Not loaded* is the answer in every other case. One configuration file is never complete, because BIG-IP keeps its built-in profiles and monitors in others.

What can be proved depends on the source:

| Source | What it proves |
|---|---|
| A UCS archive | Everything, if every configuration file in it is read. The base, user and script files are separate, and leaving them out hides links. |
| A text file | Nothing, unless the caller says with `whole` that it is the whole configuration. Text that could not be fully understood never counts. |
| A live device | Only the kinds that were read, and only if the caller says with `whole` that the account sees every partition |

**Only the catalogue decides which fields are links.** A guess from a field's name does no harm while missing targets are dropped. Once they are kept, each wrong guess looks like a broken configuration. In four sample files, 38 names had no target in the text. Only 5 were really broken. Another 20 were built-in objects, 6 were addresses that BIG-IP creates by itself, and 7 were wrong guesses or misread addresses.

**No single source shows every link.** In a test, REST did not show what iRules use. Configuration text did not show the pool that an LTM policy selects. Combine the sources, and take the link rules from the catalogue.

### What uses an object

`used_by` lists each user, the field and whether the link was found in code. Calculate it once from the links of the whole graph. Repeat it to find the virtuals that a change could affect, and remember which objects have been visited.

An empty list does not prove that nothing uses the object. `used_by` also says whether every kind that could use it was read, in every partition. For a live device the answer is always no, until a person has reviewed which kinds can use each kind. Deleting something therefore needs a UCS archive or the whole text for now.

## Changing objects

A view never changes. Make every change in a draft, which holds only what differs.

```python
draft = view.draft()
draft.rename(pool, "/Common/web-blue")
draft.edit(vs).default_pool.name    # "/Common/web-blue"
vs.default_pool.name                # "/Common/web", because the view is unchanged
draft.check()
```

| Operation | What it does |
|---|---|
| `edit(object)` | Opens an object to [change its fields and links](shared-catalogue.md#making-changes). Reading it gives what the draft would leave. |
| `rename(object, name)` | Changes its name |
| `move_folder(from, to)` | Renames everything in a folder. Links to `/Common` stay as they are. |
| `delete(object)` | Removes it and its parts |
| `add(kind, name)` | Adds a new object. Its fields can be set in the same call. |
| `reviewed(object)` | Records that a person has checked the names in an object's code or other text, and that it does not need them |
| `check()` | Returns every reason why the result would not be valid |

`check` looks only at the end result. Getting there safely is a [separate question](#the-order-of-steps).

### Renaming

Changing one name is the whole edit. Links follow because they hold the object, and names built from that name are worked out again. Comparing the draft with its view gives the plan:

1. Create the object under its new name.
2. Point each user at it.
3. Delete the old one.

Where the [administrator allows it](naming.md#changing-names), one native move replaces these steps. Either way, the plan follows the [rename rules](naming.md#changing-names).

A copy ends with a deletion, so it needs the same proof as [any other deletion](#deleting). A live device cannot give that proof yet, so there a rename needs the native move.

| What refers to it | What happens |
|---|---|
| A configuration field | Updated |
| A name built from it, such as a pool member's | Updated |
| A managed iRule that [binds the name](policy-content.md#irules) | Rendered again |
| Any other name in code | Blocks the plan until a person changes the code and calls `reviewed`. BIG-IP refuses to move or delete a pool that an iRule in use names. The name is never replaced as text. |
| A name in a field that is not described, such as a policy's pool | Updated by a native move. After a copy it would still use the old object, so it blocks the plan in the same way. |
| Something outside BIG-IP | Unknown to the graph. Mark the name as [published](naming.md#published-names). |

`check` refuses a name that another object would also have, including one built from a changed name. It also refuses a link that the new partition does not allow.

### Deleting

A deletion is refused with every reason at once:

| Reason | Meaning | What to do |
|---|---|---|
| In use | Listed objects link to it | Delete them in the same draft, or point them elsewhere |
| May be in use | Its name appears in code, or in a field that is not described | Check it, then call `reviewed` on the object that has the code |
| Not proved | Some kinds or partitions that could use it were not read | Read them |

Parts go with their owner, so a pool's members never block its deletion. Nothing is ever removed just because it was linked.

The check is made on a snapshot, and someone can start using the object afterwards. Repeat the check immediately before the write, and follow the rules for [retiring an object](reconciliation.md). Do not count on BIG-IP to refuse.

### The order of steps

A valid result does not make every order safe. Suppose that two pools swap names. Creating both new names and then deleting both old ones would delete both pools, because the names are the same. Each step must therefore be valid on the device as the steps before it leave it.

| Case | Rule |
|---|---|
| A name is still in use | Wait until its present owner has been renamed or deleted |
| A value that only one object can have is still in use, such as a node's address or a virtual's destination | Wait until its present owner has given it up. If two objects wait for each other, the plan is blocked. |
| Names form a loop, as in a swap | Move one object to a temporary name. The [naming policy](naming.md#naming-policy) supplies it. Without one, the plan is blocked. |
| A new object has the name of a deleted one | Change the existing object. Its users never lose it. |
| That change needs a field that can be set only at creation | Block the plan. Replacing the object would interrupt its users. |
| A deletion | Wait until the last user has gone. A virtual goes first, then its pool, then the monitor. |
| Code that names an object is also deleted, or no longer used | Do that first. BIG-IP refuses to delete the object until then. |
| New objects that link to each other | Create them first and link them afterwards |
| An object whose name is built from another, such as a pool member | Copy it when the other is copied |
| Two copies cannot exist, because of such a value | Use a native move, or block until there is a maintenance step. This applies to every virtual and node. |

One function in [`bigip-model`](workspace.md#target-directories-and-dependency-direction) works out this order for a single authority. A script and the estate planner both call it, so they cannot give different orders. The same draft always gives the same steps.

## Memory and lifetimes

**One view owns everything.** An object is only a view and a position in it. Links are positions too, so objects never hold each other, and there are no cycles to leak.

- Getting an object twice gives two equal values. Compare with `==`, not identity.
- Keeping one object keeps its whole view in memory. Over a long time, keep the `ref` and look it up again.
- Wrappers that hold native memory release one handle for each view, never one for each object.

**Weak references are not needed for links.** A weak link would fail whenever nothing else happened to hold the pool. They help in two other places:

- A cache of older views for each device, so that the cache does not keep them alive.
- Releasing a native view that the program forgot to close, through `weakref.finalize` in Python, `Cleaner` in Java, `AddCleanup` in Go or `FinalizationRegistry` in JavaScript. This is a safety net and not a replacement for closing it.

Never key a weak map by an object. Objects are temporary, so the entry disappears at once. Key it by `ref`.

| Language | What keeps the view | When it is released |
|---|---|---|
| Rust | The borrow checker, or an `Arc` in `Shared` | At the end of the scope, or with the last `Shared` |
| C++ | A `shared_ptr` inside each object | With the last object or view |
| C | The caller | `bigip_view_free`. Every object and string from it is then invalid. |
| Python, Ruby, Go, Java, JavaScript | Any object from it | By the garbage collector |
| Tcl | The program | `$view destroy`, which also removes its objects |

## In each language

The parts are the same everywhere. The form is what a programmer in that language would expect.

| Language | Base | Choosing by kind | `ref` as a map key |
|---|---|---|---|
| Python | Class `BigipObject` | `match` with `case ltm.Pool(name)` | Frozen dataclass |
| TypeScript | Union of classes | `o.is("ltm pool")` or `instanceof` | A string with its own type |
| Java | Interface `BigipObject` | `switch` with `case LtmPool p` | Record |
| Go | Interface `Object` | `switch o := o.(type)` | Comparable struct |
| Rust | `Object<'v>` | `LtmPool::try_from(o)` | `Eq + Hash + Ord` |
| C++ | Class `bigip::object` | `o.as<ltm::pool>()`, an `optional` | `std::hash` |
| C | Struct `bigip_object` | `bigip_as_ltm_pool(o, &pool)` | Compare with `bigip_same` |
| Ruby | Class `Bigip::BigipObject` | `case o when Ltm::Pool` | Frozen value with `eql?` |
| Tcl | TclOO class `::bigip::Object` | `$o is ltm::Pool` | The list itself |

### C

```c
bigip_status show(const bigip_view *view)
{
    bigip_ltm_virtual vs;
    bigip_ltm_pool pool;
    bigip_use uses[32];
    bigip_status status;

    if ((status = bigip_ltm_virtual_find(view, "/Common/checkout", &vs)) ||
        (status = bigip_ltm_virtual_default_pool(vs, &pool)))
        return status;

    puts(bigip_name(pool.object));
    size_t n = bigip_uses(pool.object, uses, 32);    /* the total, which can exceed 32 */
    for (size_t i = 0; i < n && i < 32; i++)
        printf("%s through %s\n", bigip_name(uses[i].object), uses[i].field);
    return BIGIP_OK;
}
```

- An object is a small struct passed by value. There is nothing to free for each one.
- Strings belong to the view. `bigip_name` returns `NULL` for an object with no name.
- Every kind has its own struct, so passing a pool where a virtual is expected does not compile.
- Typed functions are generated as `static inline` in one header for each module. They call a small set of exported functions, which keeps the binary interface stable as kinds are added.

### Go

```go
pool, err := vs.DefaultPool()
if err != nil {
    return err    // errors.Is(err, bigip.ErrNotFound)
}
users[pool]++     // objects are comparable

for _, use := range pool.UsedBy() {
    switch o := use.Object.(type) {
    case bigip.LtmVirtual:
        fmt.Println(o.Name(), use.Field)
    default:    // a bigip.GenericObject, or a type added later
        fmt.Println(o.Kind(), o.Name())
    }
}
```

- Each kind has one struct type. A link returns the object and an error, as any Go call does.
- `Name()` returns `""` for an object with no name. `ObjectRef` implements `encoding.TextMarshaler`, so it also works as a key in JSON.
- The parent in an `ObjectRef` is text, not a pointer. With a pointer, two equal references would be different map keys.
- No `Close` is needed unless the view holds native memory.

### Tcl

```tcl
bigip::with_view view $source {
    set pool [[$view get {ltm virtual /Common/checkout}] default_pool]

    foreach use [$pool used_by] {
        dict with use {puts "[$object ref] through $field"}
    }
    set seen([$pool ref]) 1
}
```

- A reference is an ordinary list, such as `{ltm pool /Common/web}` or `{sys global-settings}`. It works as an array key and with `eq`. Build it with `list`, because names can contain spaces.
- Each object is a command inside its view, made when first asked for. The same pool always gives the same command, so `$a eq $b` works.
- Tcl never collects objects. Loops do not add commands, because there is at most one for each BIG-IP object. `with_view` destroys the view when its body ends, even after an error. Keep the `ref` for use afterwards.
- A failed link gives the error code `BIGIP LINK NOT_FOUND`, for `try` and `trap`.

### Other languages

- **TypeScript.** Checking `o.kind === "ltm pool"` does not narrow the type, because a generic object's kind can be any string. Use `is` or `instanceof`. JavaScript compares objects by identity, so the view keeps one wrapper for each object it has given out. Then `===` works.
- **Java.** Objects and refs implement `equals` and `hashCode`. The `switch` always needs a default case, because kinds are open.
- **Rust.** `Object<'v>` is `Copy` and cannot outlive its view. Use `Shared` in async code and across threads.
- **C++.** Objects are values. They stay valid after the view variable goes out of scope.
- **Python.** Stubs give each link its own class, so `vs.default_pool` is an `ltm.Pool` to a type checker.
- **Ruby.** Objects are frozen and support `==`, `hash` and pattern matching. A view is `Enumerable`.

## How the Rust layers use it

```mermaid
flowchart BT
  object["bigip-object<br/>view, draft, references"]
  tree["bigip-conf-tree"] --> object
  model --> object
  device["device drivers"] --> model
  packs["modules"] --> model
  adapter --> model
  planner["orchestrator"] --> model
  audit --> model
  execution --> model
```

| Layer | What it does with objects |
|---|---|
| Drivers | Return raw fields and text. They know nothing about links. |
| [Packs](shared-catalogue.md#sources) | Say which fields are links, and to which kinds |
| Adapter | Joins a driver and the packs, and returns a graph with its coverage and revision |
| Application | Expands a document into a graph. Its objects have logical IDs and no names yet. |
| [Naming](naming.md#naming-policy) | Fills in the names. No link changes. |
| Estate | Holds one graph for each authority. Links between devices use native keys. |
| Planning | Compares a draft with its view, and turns the difference into [steps in a safe order](#the-order-of-steps) |
| Audit | Makes the same comparison, and reports it |
| Execution and journal | Store native keys and values, never a `NodeId` |

The service graph and the observed configuration are the same type. Planning and auditing therefore cannot disagree about what a difference is.

Do not give a typed object its own copy of its name, or store a link as text. Two copies are what makes a rename miss something.

## What must change in `bigip-conf-tree`

| Today | Change |
|---|---|
| Four functions resolve a short name, and they give different answers. With one name in four folders, the graph linked a virtual to a pool in an unrelated partition. | Use the [one rule above](#names-folders-and-partitions) |
| For some kinds, an absolute name also matches a longer name that ends the same way | Match full names exactly |
| `ObjectPath` rejects punctuation that BIG-IP allows. It refused 1,408 of 9,863 real path names. | Accept any name that BIG-IP returns. Check characters only when creating one. |
| A node's ID contains its line number, so editing the file changes it | Use `NodeId` in memory and `ObjectRef` outside |
| A pool selected by an LTM policy is not linked to the policy. The cleanup command in `bigip-conf-rs` then offers to delete a pool that is in use. | Link policy actions. Make cleanup use `used_by` and its coverage. |
| A link whose target is not in the text disappears without a trace | [Keep it](#links), with its name and the reason |
| Some link fields are guessed from their names. A rule inside an LTM policy is looked up as an iRule, and `min 1 of` in a pool's monitor as three monitors. | Take link fields from the catalogue |
| An IPv6 listener in a route domain is not linked to its virtual address | Compare parsed addresses, not text |
| Typed objects hold their own name and store links as strings | Keep both in the graph |
| Each link is found by scanning every object, so the time grows with the square of the size | Look objects up by reference |

### Order of work

1. Fix cleanup, because it can suggest deleting something in use. This does not need the new package.
2. Add `bigip-object` with kinds, references and names. Move the value types. Replace the four name functions.
3. Build the new graph beside the old one. Compare their links on every sample, and explain each difference and each link that has no target.
4. Move cleanup, rename, search and validation in `bigip-conf-rs` to the new graph. Remove the old one.
5. Use it in this repository's first [workspace step](workspace.md#order-of-work), in place of the closed `Kind` and `ObjectId`.
6. Generate the typed objects from the [catalogue](shared-catalogue.md#what-is-generated), in Rust first and then in each wrapper.

## Evidence from a prototype

A copy of `bigip-conf-tree` was given this model, and its 164 existing tests still passed. A whole lab device, with 12,988 objects and about 8,800 links, was built from parsed REST data in about 0.1 seconds.

| Check | Result |
|---|---|
| Same links as today's graph | Yes, on both configuration files tried. The wrong-partition links were gone. |
| Rename | Configuration links and 16 pool member names followed. A name in an iRule was listed for review. |
| Delete | Refused while in use, allowed together with its users, and *not proved* when a kind was not read |
| Order of steps | 1.5 million random drafts of pools, members, nodes and virtuals, half of them with native moves allowed. The 798,156 that passed `check` each ran, step by step, on a simulated device. It refuses a taken name, a missing target and a deletion of something in use. Every one ended exactly as its draft said. |
| Objects from another view | Refused in C, C++, Go, Java, Python, Ruby, Rust, Tcl and TypeScript. Objects from another draft were tried in Rust and Python, and refused. |
| Links with no target | Kept, and *not found* only when every possible kind was read |
| Wrong kind | Rejected by the compiler or type checker in C, C++, Go, Java, Python, Rust and TypeScript |
| Leaks | None found in any language. C and C++ were also checked with memory tools. |
| Memory for every kind, name and link, without other fields | Go 3.5 MB, Python 10 MB. In Tcl, making every object a command added 28 MB in version 8.6 and 44 MB in 9.0, in 0.03 seconds. |
| All 1,050 kinds | Go and TypeScript each compiled a minimal class for every kind in about 3 seconds |

C and C++ used a library built from the Rust model. The other wrappers used small hand-written versions. The full draft was tested in Rust. Other languages tried only its form, on a few objects.

In the first version of this prototype, a swap of two names passed `check`, and the plan then deleted both objects. The random test was written to catch that kind of fault, and found more. Keep it as a permanent test.

## What has been built

The first slice reads virtual servers, pools, members, nodes and iRules, follows their links, and plans edits, renames and deletions. It works in Rust, Python and Go, from text, a UCS archive and iControl REST. It never writes to a device.

| Part | Where |
|---|---|
| Views, drafts, references and links | `bigip-object` in `bigip-conf-tree-rs` |
| Reading configuration text into a view | `bigip_conf_tree::objects` |
| LTM link rules, REST replies and the order of steps | `crates/bigip-model` |
| Loading from a device or an archive | `bigip_control::load` |
| Python | `f5orchestrator.objects`, `f5orchestrator.ltm` and `Adaptor.load` |
| Go | `Adaptor.Load`, `View`, `Draft` and the `Ltm` types |

The same example runs in each language: [Python](../../bindings/python/examples/objects.py), [Go](../../bindings/go/examples/objects/main.go) and [Rust](../../crates/bigip-control/examples/objects.rs). `bindings/tests/test_objects.py` runs one of them on text and over HTTPS, and compares what it prints with one expected result. The order of steps is tested with random drafts on a simulated device.

### How a wrapper calls the model

Rust builds the view once and gives it to the wrapper as one message: every object with its values, links and positions. The wrapper follows links by itself after that. Names found in code are included, but the code is not.

- **Python** keeps the view and the draft in Rust, and sends each edit as it is made. A mistake is reported on the line that made it.
- **Go** starts a new process for each call, so it sends the view back with all the edits. `Check` and `Plan` report the first mistake.

This message is private to one version of a wrapper and its library. Never store it or send it to another program.

### What building it showed

- **A REST page without its members looks like empty pools.** Ask for each page by number, and ask for the members every time.
- **One reading is not enough.** The generation numbers are compared between two readings, and a change means reading again.
- **Text leaves out defaults.** REST gives a pool's load balancing mode and a member's ratio every time, and text only if they were changed. The [catalogue](shared-catalogue.md#sources) needs each default, or the two sources never agree.
- **REST does not unescape text.** It returns a quotation mark, a question mark or a backslash with a backslash before it, exactly as tmsh prints it. Undo that when reading, or REST and text disagree. Add it when writing: BIG-IP accepts a description with plain quotation marks and silently drops them.
- **Type checkers need every name written down.** A Python class that looks names up at run time accepts any spelling. Generate one property for each field and link.

### What a device showed

The model was compared with a lab device running BIG-IP 21.1. Every change was made to test objects, which were deleted afterwards.

| Check | Result |
|---|---|
| Reading | Rust, Python and Go gave the same report over REST. REST and text gave the same objects, once REST text was unescaped. |
| Deleting | BIG-IP was asked to validate the deletion of every pool, node, virtual and iRule on the device, without making the change. The model gave the same answer for all of them. |
| Short names in an iRule | The model is stricter on purpose. BIG-IP allows a deletion that makes the iRule use another object of the same name. |
| Partitions and unique values | 20 changes, such as a link to another partition, two virtuals with one listener and two nodes with one address. `check` and BIG-IP gave the same answer for each. |
| Order of steps | 146 random drafts. The 73 that had a plan ran step by step, 214 steps in all. BIG-IP refused none of them, and every result was as the draft said. |
| Native move of a node | Its pool members are renamed with it, and links follow |
| Native move of a pool | Virtuals and LTM policies follow. It is refused while an iRule in use names the pool. |
| A transaction | A pool can be deleted before the virtual that uses it, if both are in one transaction. The plan does not rely on that. |

These are the results after some faults were fixed. The device showed each of them, and no earlier test had:

- **Short names in an iRule** were looked up from the iRule's own folder, so the model allowed two deletions that BIG-IP refuses. It also counted only the nearest match.
- **A rename by copying** planned to delete an object that an iRule or policy still named. BIG-IP refuses that step, with both the old and the new object in place.
- **On a live device**, the same could happen because of an object that had not been read.
- **A new virtual** could take the listener of another. It did not state its defaults, so the two looked different.
- **Text from REST** kept its escapes.

The simulated device now refuses to move or delete a pool that code names, so the random test covers that too.

### Not built or tested yet

- Which match of a short name an iRule uses first. The order above is the likely one, but it was not tested with traffic.
- Writing anything to a device. The lab test turned each step into a tmsh command with a separate private tool.
- Changing code in a draft. A rename that code blocks takes two plans, with the code changed by hand between them.
- A virtual that moves to another folder, a new use of an iRule, or a new object with a nearer name. Each can change what a short name in code means. The links in code are worked out when a view is built, so a draft does not notice.
- The defaults of a new object. A preview shows only what was set, and BIG-IP fills in the rest.
- Every other kind, and the other wrappers. Other kinds are generic objects for now.
- Reading views through tmsh or SSH, loading a single object by name, and `extend`.
- Noticing that the device changed between reading and planning.
- Accounts that see only some partitions.

## Checks

- **One object, every source.** The same device read through REST, tmsh and an archive gives equal references and links, or a stated reason for each difference.
- **Names.** Every name on a lab device converts to text, a URL and JSON, and back.
- **Short names.** Put one name in five folders. Every wrapper and parser finds the same ones, and none finds it in an unrelated partition.
- **Rename.** Renaming any object and renaming it back gives an empty plan.
- **Order.** Random drafts that pass `check` run step by step on a simulated device and end as the draft says. Removing any one ordering rule makes this test fail.
- **Ownership.** Every function that takes an object refuses one from another view.
- **Missing targets.** No sample file reports a broken link that a person would not agree with.
- **Delete.** For every object on a lab device, compare the answer with BIG-IP's own. Any deletion that BIG-IP refuses and the model allows is a bug.
- **Lifetimes.** Load and drop a large view many times in each language, and follow every link. Memory stays level.
- **Loading.** Reading the same objects in a different order gives the same references, plans and digests.
