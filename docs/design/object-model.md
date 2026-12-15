# Object model

**Proposed design** · [Shared catalogue](shared-catalogue.md) · [Native types](native-types.md) · [Naming and ownership](naming.md) · [Workspace](workspace.md) · [Public API](api/README.md)

Every BIG-IP object has one common form: a kind, usually a name, and links to other objects. The same model sits under the parsers, drivers, planner and every wrapper. A link points to the object, not to its name, so a rename reaches every user of it.

```python
pool = box.get(ltm.Virtual, "/Common/checkout").default_pool

pool.kind          # "ltm pool"
pool.name          # "/Common/web"
for use in pool.used_by:
    print(use.object, use.field)    # ltm virtual /Common/checkout default_pool
```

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

An object with no name gives the language's empty value. Never invent one, and never use an empty string in data to mean "no name". Names can hold spaces, colons, `%` and other punctuation, so no separator is safe when splitting them.

**The name alone is not the identity.** One name was used by six kinds on the same device. A reference always includes the kind.

## Identifiers

| Identifier | What it is | Lasts for | Use it for |
|---|---|---|---|
| `ObjectId` | Position in a loaded graph | That graph and its drafts | Links inside the graph. Never shown, saved or sent. |
| `ObjectRef` | Kind, name and parent | Until the object is renamed | Map keys, logs, messages, finding the object again |
| [Native key](naming.md#identity) | An `ObjectRef` and the authority it is on | Until the object is renamed | Plans, claims, journals, links between devices |
| [Logical ID](naming.md#identity) | The application's name for a part | The life of the resource | Application documents and ownership |

`ObjectId` is what makes a rename simple. Links hold it, so they do not change when a name does. It means nothing outside its graph, and using it with another one is an error.

BIG-IP gives no permanent ID that works for every kind. If someone renames an object on the device, the next read shows one object gone and another created. Only a [name binding](naming.md#identity) and a person can say that they are the same. If a kind does have an ID, test that it survives a rename before relying on it.

The [public API](api/README.md#common-records) already uses `Ref<T>` for stored content, so this type is `ObjectRef` everywhere.

## Names, folders and partitions

**Inside the model every name is full.** On the lab device, all but one of 8,218 reference values were full paths. The other was a partition, which has a bare name. Short names come from people, tmsh sessions and iRules. Resolve them once, as they enter.

| Source of a short name | Looked up from |
|---|---|
| tmsh | The session's current folder. A driver sets this itself and never relies on the default. |
| A person or an application document | A folder that the call or document states |
| An iRule | The iRule's own folder |

Look in that folder, then in `/Common`, and nowhere else. If neither has it, the link is *not found*. Never search other partitions for a similar ending. F5's public pages do not say how an iRule resolves a short name. Test that order on a device, and until then mark such links as assumed.

**The same short name in two folders is two objects.** `/East/web` and `/West/web` are not equal and never match by accident. To compare tenants on purpose, ask for names relative to a folder:

```python
east = {o.ref.relative_to("/East"): o for o in box.within("/East")}
west = {o.ref.relative_to("/West"): o for o in box.within("/West")}
```

**An object can use its own partition and `/Common`.** F5 documents that [an object in `/Common` cannot refer to another partition](https://techdocs.f5.com/en-us/bigip-21-1-0/big-ip-systems-user-account-administration/administrative-partitions.html), and that iRules are exempt.

- Moving a virtual to `/Common` fails if its pool stays behind. Moving the pool to `/Common` works. Check every link after a change, in both directions.
- An [older F5 manual](https://techdocs.f5.com/kb/en-us/products/big-ip_ltm/manuals/product/bigip-system-folders-administration-11-6-0/1.html) also seems to bar links between two folders of one partition. The current one does not say. Test it on a device.
- An object in `/Common` can be used from every partition. An account that sees only some partitions can never prove that it is unused.
- A folder also sets the device group and traffic group of what is in it. Moving an object to another folder can change where it is synchronised and how it fails over, so the plan must show that.

**Route domains scope addresses, not names.** `10.0.0.1%5` and `10.0.0.1%2` can coexist, but two virtuals in one folder still need different names. An address without `%` uses the [default route domain of its partition](https://techdocs.f5.com/kb/en-us/products/big-ip_ltm/manuals/product/tmos-routing-administration-13-1-0/9.html), or 0 if it has none. The text alone is therefore ambiguous. Fill in the route domain when the object is loaded, and keep the original text in `raw`. Moving an object between partitions can change its address without changing the text.

## Links

A link records the field it came from, the object it points to and how it was found. The target can be named in several ways, and the catalogue says which applies:

- **By name**, such as a virtual's pool.
- **By number.** `%5` in an address points to the route domain whose `id` is 5. Renaming the route domain does not affect it.
- **By part of a name.** A pool member is named after its node and port, so its name is worked out from the node.
- **In code**, such as a pool named in an iRule.

A target that does not exist is kept as a reference with the state *not found*. [Failed links](shared-catalogue.md#when-a-link-cannot-be-followed) keep their rules.

**No single source shows every link.** In a test, REST did not show what iRules use. Configuration text did not show the pool that an LTM policy selects. Combine the sources, and take the link rules from the catalogue.

### What uses an object

`used_by` lists each user, the field and whether the link was found in code. Calculate it once from the links of the whole graph. Repeat it to find the virtuals that a change could affect, and remember which objects have been visited.

An empty list does not prove that nothing uses the object. `used_by` also says whether every kind that could use it was read, in every partition.

## Changing objects

A loaded graph never changes. Make changes in a draft, which holds only what differs and can be read like any other graph.

```python
draft = box.draft()
draft.rename(pool, "/Common/web-blue")
draft[vs].default_pool.name    # "/Common/web-blue"
vs.default_pool.name           # "/Common/web", because the loaded graph is unchanged
draft.check()
```

### Renaming

Changing one name is the whole edit. Links follow because they hold the object, and names built from that name are worked out again. Comparing the draft with the graph gives the plan:

1. Create the object under its new name.
2. Point each user at it.
3. Delete the old one.

Where the [administrator allows it](naming.md#changing-names), one native move replaces these steps. Either way, the plan follows the [rename rules](naming.md#changing-names).

| What refers to it | What happens |
|---|---|
| A configuration field | Updated |
| A name built from it, such as a pool member's | Updated |
| A managed iRule that [binds the name](policy-content.md#irules) | Rendered again |
| Any other name in code | Listed for a person to review. It is never replaced as text. |
| Something outside BIG-IP | Unknown to the graph. Mark the name as [published](naming.md#published-names). |

`draft.move_folder("/East", "/East2")` renames everything in a folder. Links to `/Common` stay as they are.

`check` looks at the end result, so two objects can swap names in one draft. It refuses a name that is already taken and a link that the new partition does not allow.

### Deleting

A deletion is refused with every reason at once:

| Reason | Meaning | What to do |
|---|---|---|
| In use | Listed objects link to it | Delete them in the same draft, or point them elsewhere |
| May be in use | Its name appears in code | Review the code |
| Not proved | Some kinds or partitions that could use it were not read | Read them |

Parts go with their owner, so a pool's members never block its deletion. Users are deleted before what they use. Nothing is ever removed just because it was linked.

The check is made on a snapshot, and someone can start using the object afterwards. Repeat the check immediately before the write, and follow the rules for [retiring an object](reconciliation.md). Do not count on BIG-IP to refuse.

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

for use := range pool.UsedBy() {
    switch o := use.Object.(type) {
    case bigip.LtmVirtual:
        fmt.Println(o.Name(), use.Field)
    default:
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
bigip::with_view box $source {
    set pool [[$box get {ltm virtual /Common/checkout}] default_pool]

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
  object["bigip-object<br/>graph, draft, references"]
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
| Planning | Compares a draft with what was observed, and turns the difference into steps |
| Audit | Makes the same comparison, and reports it |
| Execution and journal | Store native keys and values, never an `ObjectId` |

The service graph and the observed configuration are the same type. Planning and auditing therefore cannot disagree about what a difference is.

Do not give a typed object its own copy of its name, or store a link as text. Two copies are what makes a rename miss something.

## What must change in `bigip-conf-tree`

| Today | Change |
|---|---|
| Four functions resolve a short name, and they give different answers. With one name in four folders, the graph linked a virtual to a pool in an unrelated partition. | Use the [one rule above](#names-folders-and-partitions) |
| For some kinds, an absolute name also matches a longer name that ends the same way | Match full names exactly |
| `ObjectPath` rejects punctuation that BIG-IP allows. It refused 1,408 of 9,863 real path names. | Accept any name that BIG-IP returns. Check characters only when creating one. |
| A node's ID contains its line number, so editing the file changes it | Use `ObjectId` in memory and `ObjectRef` outside |
| A pool selected by an LTM policy is not linked to the policy. The cleanup command in `bigip-conf-rs` then offers to delete a pool that is in use. | Link policy actions. Make cleanup use `used_by` and its coverage. |
| An IPv6 listener in a route domain is not linked to its virtual address | Compare parsed addresses, not text |
| Typed objects hold their own name and store links as strings | Keep both in the graph |
| Each link is found by scanning every object, so the time grows with the square of the size | Look objects up by reference |

### Order of work

1. Fix cleanup, because it can suggest deleting something in use. This does not need the new package.
2. Add `bigip-object` with kinds, references and names. Move the value types. Replace the four name functions.
3. Build the new graph beside the old one. Compare their links on every sample, and explain each difference.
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
| Wrong kind | Rejected by the compiler or type checker in C, C++, Go, Java, Python and TypeScript |
| Leaks | None found in any language. C and C++ were also checked with memory tools. |
| Memory for every kind, name and link, without other fields | Go 3.5 MB, Python 10 MB. In Tcl, making every object a command added 28 MB in version 8.6 and 44 MB in 9.0, in 0.03 seconds. |
| All 1,050 kinds | Go and TypeScript each compiled a minimal class for every kind in about 3 seconds |

C and C++ used a library built from the Rust model. The other wrappers used small hand-written versions that only read. Drafts were tested in Rust and C.

Not tested: writing a rename or deletion to a device, partition rules on a device, how iRules resolve short names, accounts that see only some partitions, a view backed by native memory in Python, Java or JavaScript, and Ruby 3.

## Checks

- **One object, every source.** The same device read through REST, tmsh and an archive gives equal references and links, or a stated reason for each difference.
- **Names.** Every name on a lab device converts to text, a URL and JSON, and back.
- **Short names.** Put one name in five folders. Every wrapper and parser finds the same one, and none finds it in an unrelated partition.
- **Rename.** Renaming any object and renaming it back gives an empty plan.
- **Delete.** For every object on a lab device, compare the answer with BIG-IP's own. Any deletion that BIG-IP refuses and the model allows is a bug.
- **Lifetimes.** Load and drop a large view many times in each language, and follow every link. Memory stays level.
- **Order.** Loading the same objects in a different order gives the same references, plans and digests.
