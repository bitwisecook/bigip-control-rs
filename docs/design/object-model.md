# Object model

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Shared catalogue](shared-catalogue.md) · [Native types](native-types.md) · [Naming and ownership](naming.md) · [Public API](api/README.md) · [Limits of the library](#limits-of-the-library)

Every BIG-IP object has one common form: a kind, usually a name, and links to other objects. The parsers, the drivers, the planner and every binding use the same model. A link points to the object and not to its name. Thus a new name reaches every user of the object.

## Read evidence and draft changes

An [observation](../glossary.rst#term-Observation) holds the result of a
particular read or the evidence supplied by a fixture. A [view](../glossary.rst#term-View)
makes the observations available as typed objects and links. Preserve a link's
resolution reason when its destination is unavailable. A missing target in a
view does not establish that it is absent on the appliance.

<a id="observation-flow-diagram"></a>

<!-- diagram: linked observation-flow -->

![An explicit load returns a view. A draft and the starting evidence feed a preview. Checked execution requires separate admission.](../guides/observation-flow.svg)

[Diagram source](../guides/observation-flow.dot) · [References and identities](#identifiers) ·
[Draft changes](#changes-to-objects) · [Apply a checked change](layers.md#virtual-transactions)

<a id="follow-a-pool-example"></a>

Inspect a listener and its default pool without opening a network connection.
Run from the repository root with the Python binding installed.

<!-- example-links: follow-a-pool -->

```python
from bigip_control import Adaptor, Connection
from bigip_control.model import ltm

adaptor = Adaptor.open({"site": Connection.file("fixtures/checkout.scf")})
view = adaptor.device("site").load(ltm.Virtual, "/Common/checkout", follow=["default_pool"])
listener = view.get(ltm.Virtual, "/Common/checkout")
assert listener is not None and listener.default_pool is not None
print(listener.default_pool.name)
```

[Python `View`](https://bitwisecook.github.io/bigip-control-rs/python-api/api/bigip_control.View.html#bigip_control.View) ·
[Python `ObjectRef`](https://bitwisecook.github.io/bigip-control-rs/python-api/api/bigip_control.model.objects.ObjectRef.html#bigip_control.model.objects.ObjectRef) ·
[Python model and transaction guide](../../bindings/python/docs/adaptor.md#read-an-object-and-follow-its-links)

Three words have one meaning on every page:

| Word | Meaning |
|---|---|
| Device | A live BIG-IP, or an archive, that you can [read](api/adapter.md) |
| View | The objects that one load returned. A view never changes. |
| [Draft](#changes-to-objects) | The changes to one view. A draft is the only way to make a change. |

## Where it lives

The model is the package `bigip-object` in the [bigip-conf-tree-rs](https://github.com/bitwisecook/bigip-conf-tree-rs) repository.

- `bigip-object` holds kinds, names, references, links, graphs and drafts. It uses only the Rust standard library.
- `bigip-conf-tree` depends on it, and fills it from configuration text. That package also depends on the Tcl parser and registry, which are large and have a [different licence](shared-catalogue.md#licences-of-the-sources). A program that only names a pool does not depend on them.
- This repository uses `bigip-object`. It does not define a second type for an object, a kind or a path.

| Part | Where |
|---|---|
| Views, drafts, references and links | `bigip-object` |
| Configuration text to a view | `bigip_conf_tree::objects` |
| Order of steps | `bigip-object` orders links. `bigip-planner` applies the device rules, as the [layers](layers.md#how-the-code-moves) say. |
| A device or an archive to a view | `bigip_control::load` |
| Python | `bigip_control.model.objects`, `bigip_control.model.ltm` and `Adaptor.load` |
| Go | `Adaptor.Load`, `View`, `Draft` and the `Ltm` types |

The same example runs in [Python](../../bindings/python/examples/model/objects.py), [Go](../../bindings/go/examples/model/objects/main.go) and [Rust](../../crates/control/examples/objects.rs).

## What an object is

| Part | Rule |
|---|---|
| `kind` | What the object is, such as `ltm/virtual` or `ltm/profile/http2`. This catalogue form is the one form in every API, file and catalogue ID. The tmsh form `ltm virtual` is only in the tmsh driver and its codec. |
| `name` | The full name. It can be absent. |
| `ref` | The kind, the name and the parent as one small value |
| `parent` | The object that contains this object, such as the pool of a pool member |
| `links` | What the object uses |
| `used_by` | What uses the object |

**The word is `kind` because BIG-IP uses `type`.** Many kinds have a BIG-IP field with the name `type`, such as a data group. No kind has a field with the name `kind`.

**Kinds are open.** If a binding does not know a kind, it gives a generic object with the same parts. Aliases such as `net fdb vlan` and `net vlan` are one kind, and the catalogue selects it. Equal names never prove that two objects are the same.

**Names have three forms.**

| Form | Example |
|---|---|
| A path | `ltm pool /Common/web` |
| A bare name, outside all partitions | `sys db log.level`, `net interface 1.1` |
| No name, because there is only one | `sys global-settings` |

**A name can occur more than once.** In some kinds that the catalogue does not describe, BIG-IP lists more than one object with the same name. The model makes them one object, which you can read and link to. You cannot rename, move or delete it, because nothing tells which object you mean.

An object without a name gives the empty value of the language. Never invent a name, and never use an empty string in data to mean "no name". Names can hold spaces, colons, `%` and other punctuation, so no separator is safe to divide them. Accept every name that BIG-IP returns. Examine the characters only when you create a name.

**The name alone is not the identity.** Objects of different kinds can have the same name. Thus a reference always includes the kind.

## Identifiers

| Identifier | What it is | Lifetime | Use |
|---|---|---|---|
| `NodeId` | Position in the graph of a view | That view and its drafts | Links in the graph. It is never shown or saved. |
| `ObjectRef` | Kind, name and parent | Until the object gets a new name | Map keys, logs and messages, and to find the object again |
| [Native key](naming.md#identity) | An `ObjectRef` and the authority that has it | Until the object gets a new name | Plans, claims, journals and links between devices |
| [Logical ID](naming.md#identity) | The name that the application gives to a part | The life of the resource | Application documents and ownership |

`NodeId` makes a rename simple. Links hold it, so they do not change when a name changes. It has no meaning outside its graph. In a different view, the same number is a different object, and the number does not show this.

Thus no function of a binding takes or returns a `NodeId`. Programs pass objects, and an object knows its view. In Rust, positions are only in the `graph` module, for packages that extend the model. A binding also exchanges them with its own copy of the Rust library, in [one private message](#how-a-binding-calls-the-model).

A view or a draft refuses an object from a different view, and the error gives this reason. To use an object with a newer view, find it there with `view.get(pool.ref)`. An object that you add to a draft is valid only in that draft.

BIG-IP gives no permanent ID that is valid for every kind. If a person renames an object on the device, the next read shows that one object is gone and a new object is there. Only a [name binding](naming.md#identity) and a person can tell that they are the same. If a kind has an ID, use it only if it does not change after a rename.

The [public API](api/README.md#common-records) uses `Ref<T>` for stored content, so this type is always `ObjectRef`.

## Names, folders and partitions

**In the model, every name is full.** BIG-IP keeps full paths in its references. A partition is an exception, because it has a bare name. Short names come from people, tmsh sessions and iRules. Resolve them one time, when they enter the model.

| Source of a short name | Where to look |
|---|---|
| tmsh | The current folder of the session. A driver sets this folder, and never relies on the default. |
| A person or an application document | A folder that the call or the document gives |
| An iRule | The folder of each virtual server that uses the iRule, and not the folder of the iRule |

For a name that is not in an iRule, look in that folder, then in `/Common`, and in no other place. If neither has the name, the link is *not found*. Match the full name. Do not look in other partitions for a name with the same end. Such a match can link a virtual server to the wrong pool.

**A short name in an iRule can mean more than one object.** BIG-IP looks in the folder of the virtual server, at the top of that partition, and in `/Common`. Thus one iRule in `/Common` can use a different pool for each virtual server. If you delete one of the matches, BIG-IP accepts it, and the iRule uses another match without a message.

F5 does not document the sequence for a pool. For a data group, F5 documents only `/Common`. Thus the model counts every match as a use. If no virtual server uses the iRule, the search starts in the folder of the iRule.

**The same short name in two folders is two objects.** `/East/web` and `/West/web` are not equal. To compare two tenants, ask for names relative to a folder:

```python
east = {o.ref.relative_to("/East"): o for o in view.within("/East")}
west = {o.ref.relative_to("/West"): o for o in view.within("/West")}
```

**An object can use its own partition and `/Common`.** F5 documents that [an object in `/Common` cannot refer to another partition](https://techdocs.f5.com/en-us/bigip-21-1-0/big-ip-systems-user-account-administration/administrative-partitions.html), and that iRules are an exception.

- If you move a virtual server to `/Common` and its pool does not move, the change fails. If you move the pool to `/Common`, the change is valid. After a change, examine every link in the two directions.
- An iRule can name a pool in any partition. A virtual server can use an iRule only from its own partition or from `/Common`.
- A link between two folders of one partition is valid. An [older F5 manual](https://techdocs.f5.com/kb/en-us/products/big-ip_ltm/manuals/product/bigip-system-folders-administration-11-6-0/1.html) can give a different impression.
- Every partition can use an object in `/Common`. An account that sees only some partitions can never prove that such an object is not in use.
- A folder also sets the device group and the traffic group of its contents. If you move an object to a different folder, its synchronisation and its failover can change. Thus the plan must show this change.

**Route domains give a scope to addresses, not to names.** `10.0.0.1%5` and `10.0.0.1%2` can exist together, but two virtual servers in one folder must have different names. An address without `%` uses the [default route domain of its partition](https://techdocs.f5.com/kb/en-us/products/big-ip_ltm/manuals/product/tmos-routing-administration-13-1-0/9.html), or 0 if the partition has none. Thus the text alone is ambiguous. Add the route domain when you load the object, and keep the original text in `raw`. Compare parsed addresses and not text. If you move an object to a different partition, its address can change although the text does not.

BIG-IP shows an address without `%` when its route domain is the current default of its partition, through tmsh and REST. Thus a change of that default changes the text of each address in the partition, and changes no object. Unique keys, differences and identity use the parsed address with its route domain, never the text.

**A write pins the address in effect.** An approved address must not change its meaning before the submit, for example because the target partition is different or its default changed.

- The plan records the address in effect, with its route domain, and keeps the text that the program gave.
- A codec writes the route domain explicitly where the path accepts it. An explicit `%0` stays explicit.
- A codec that writes the address without the route domain relies on the default of the target partition. Then the baseline holds that default, and the driver reads it again immediately before the commit. If it changed, the unit qualifies again.
- An explicit route domain and one that comes from the default are different values in an edit, also when they are equal now.
- Tests: an explicit and an inherited route domain, a default that changes between the preview and the submit, and a move between partitions.

## Links

A link records its field, its target object and how the model found it. A target can have its name in different forms, and the catalogue tells which form applies:

- **By name**, such as the pool of a virtual server.
- **By number.** `%5` in an address points to the route domain that has the `id` 5. A new name for the route domain does not change the link.
- **By part of a name.** The name of a pool member comes from its node and port, so the model calculates it from the node.
- **In code**, such as a pool that an iRule names.

**The model keeps a link that has no target.** The link holds the name, the possible kinds and one of two reasons. The rules for [failed links](shared-catalogue.md#when-a-link-cannot-be-followed) then apply.

- *Not found* must have proof. Every possible kind was read in full.
- *Not loaded* is the answer in every other case. One configuration file is never complete, because BIG-IP keeps its built-in profiles and monitors in other files.

The source sets what the model can prove:

| Source | What it proves |
|---|---|
| A UCS archive | Everything, if you read every configuration file in it. The base, user and script files are separate. If you omit one, you do not see its links. |
| A text file | Nothing, unless the caller uses `whole` to state that the text is the full configuration. Text that the parser did not fully understand never counts. |
| A live device | Only the kinds that were read, and only if the caller uses `whole` to state that the account sees every partition |

Text can define one object more than once. BIG-IP merges the definitions in load order, and the reader does the same where a test on a device gave the rule: a later value wins, a field that it leaves out stays, the members of a pool and the `vlans` of a virtual server are joined, and the place of an iRule in `rules` is its priority. In every other case the object is ambiguous: its presence is unknown, and a plan cannot change it.

**Only the catalogue decides which fields are links.** The model does not guess from the name of a field, because each wrong guess looks like a broken configuration. A name without a target is often not an error. It can be a built-in object, or an address that BIG-IP creates.

**No single source shows every link.** A REST read shows only the kinds that it asks for. Configuration text shows the pool that an LTM policy selects, but the catalogue does not describe that field as a link. Thus the model finds the pool only as a name in text. Combine the sources, and take the link rules from the catalogue.

### What uses an object

`used_by` lists each user and the field. It also tells if the link is in code. The model calculates it one time from the links of the full graph. To find the virtual servers that a change can affect, use `used_by` again on each result, and record the objects that you visited.

An empty list does not prove that the object is not in use. `used_by` also tells if every kind that can use the object was read, in every partition. For a live device the answer is always no, because the list of kinds that can use each kind is not complete. Thus, to delete an object, use a UCS archive or the full text.

### How to read a device

- **Ask for the members of each pool, and ask for each page by its number.** A REST page without its members looks like a set of empty pools.
- **Read two times.** The loader compares the generation numbers of the two readings. If a number changed, it reads again. If the configuration continues to change, the load fails.
- **Add the defaults.** REST always gives the load balancing mode of a pool and the ratio of a member. Text gives them only if they are not the default. The catalogue must hold each default, because the two sources do not agree without it.
- **Remove the escapes from REST text.** REST returns a quotation mark, a question mark or a backslash with a backslash before it, as tmsh prints it. Add the escapes when you write. BIG-IP accepts a description with plain quotation marks, and then removes the marks without a message.
- **Keep the backslashes of a monitor.** The text that a monitor sends and expects (`send`, `recv`, `recv-disable`) is stored as it was sent, so `\r` and `\\r` are different values. Give a quotation mark in it as `\"`. The value in the SDK is the stored text, and no carrier changes it.

## Changes to objects

A view never changes. Make every change in a draft, which holds only the differences. A [transaction](layers.md#edit-through-the-transaction) is a draft that is bound to one device. Use a draft alone for an archive, or for a plan without a device.

```python
draft = view.draft()
draft.rename(pool, "/Common/web-blue")
draft.edit(vs).default_pool.name    # "/Common/web-blue"
vs.default_pool.name                # "/Common/web", because the view is unchanged
draft.check()
```

| Operation | What it does |
|---|---|
| `edit(object)` | Opens an object so that you can [change its fields and links](shared-catalogue.md#how-to-make-changes). A read gives the value that the draft will leave. `update` sets more than one field, and the catalogue checks them together. |
| `rename(object, name)` | Changes the name |
| `move_folder(from, to)` | Changes the name of everything in a folder. Links to `/Common` do not change. |
| `delete(object)` | Removes the object and its parts |
| `add(spec)` | Adds a new object from a [spec](shared-catalogue.md#how-to-make-changes) of its kind, such as `ltm.PoolSpec(name, …)`, and returns its handle. This is the one way to add an object. |
| `reviewed(object)` | Records that a person examined the names in the code or text of an object, and that the object does not use them |
| `check()` | Returns every reason why the result is not valid |
| `preview()` | Returns ordered steps and review items, or the evidence that blocks the order. It uses the loaded view. Rust imports `bigip_control::DraftPreview`. |

`check` examines only the end result. The [order of steps](#the-order-of-steps) makes sure that each step on the way is also valid.

### Rename

The new name is the full edit. Links stay correct because they hold the object. The model calculates again each name that comes from the changed name. The difference between the draft and its view gives the plan:

1. Create the object with its new name.
2. Point each user to it.
3. Verify.
4. Retire the old object, after a separate retirement check.

If the [administrator lets you use it](naming.md#how-to-change-names), one native move replaces these steps. In the two cases, the plan obeys the [rename rules](naming.md#how-to-change-names).

**One request, a qualified strategy.** The caller gives the object and its new name one time. The pure preview gives a strategy, its steps and the evidence that qualifies it, or the users, capabilities and decisions that block it. A rename in the same folder is not a move to another folder or partition. The preview shows each change of address, allowed references, ownership and serving or sync domain, also when only the name changes. A move across authorities is an estate migration. A rename of a bound resource is an explicit lifecycle request, not a result of a new naming policy.

| Strategy | When it is eligible |
|---|---|
| Native move | The kind, build, principal, change of namespace, the setting that enables the move, and the real effects of the move on each user are qualified. The administrator already enabled the setting. A checked atomic move needs the move and its fence in the same native path. The preview lists the implicit rewrites, the effects on policy and at run time, and the conditions of the inverse. The move is a distinct strategy with its own proof: F5 calls it experimental and warns about statistics and GTM. In the lab it rewrote some references, and it refused a pool that an attached iRule names. Support stays within the effects that each operation showed. |
| Stage, repoint, verify, retire | Coexistence, a full copy, ownership, readiness at run time and an eligible switch for the users are each qualified. Unknown or unowned content stays, or the copy is blocked. A switch that needs more than one native unit shows its intermediate exposure and needs approval. The plan can reach a verified switch while the retirement waits. The old object stays while it has active, uncertain, external or kept users. Its delete needs a separate retirement check with the same proof as [each other deletion](#delete). |
| Blocked, or a maintenance plan | The destination is in use, the two names cannot exist together, a reference cannot be resolved, or no inverse qualifies. A swap can use a temporary name that was approved and checked for collisions. That intermediate state needs coverage, claims and a path to resume or compensate, like each other step. |

A kind with no native move, such as an LTM policy, a data group or a wide IP, can use only the staged strategy, and only when each stage qualifies.

**Find the users.** Qualification needs a bounded **read of reverse dependencies**. A load of a pool that follows its member and monitor links goes in the wrong direction. The read plan comes from the potential users that the catalogue lists, with kind, field path, facet, authority, partition visibility, and each other source that the coverage needs. A native reverse index is used only where it is qualified. Otherwise the adaptor loads the forward projections and builds the reverse index. A read of the old object, or no match in one projection, does not prove that there are no users. A target in `/Common` can have users in partitions that the writer cannot read. Where the policy permits, a reader with the rights gives fresh evidence for that scope, separately from the principal that writes. The schema now covers five LTM kinds, and the live loader follows only outgoing paths. A reverse closure across the catalogue, and coverage that knows the principal, are work of the new design.

**The transition can recover.** The logical ID of the application stays. The plan reserves the destination against collisions, and keeps claims on the old key, the new key, the dependants that change, and each temporary key. Execution records the pending change of identity before the submission. The old key is closed to new managed attachments at the right step, and the limits on external writers are proved or qualified. The new name binding is published after the effect is verified. If a worker stops after the device changed and before the binding record moved, the next worker inspects the recorded attempt, both names and the dependent references. A match at the destination alone does not identify the effect. A compensation qualifies its own footprint now, and switches back to the kept object or does a separately qualified inverse move. The claims and the rollback dependencies stay until the outcome is resolved.

**Example.** A rename of `/Shop/blue` to `/Shop/azure`. The preview gives the old and new keys, the parts of the pool, the default pool edge of each virtual server that it found, each LTM policy action that selects the pool, and each code or external selector that names it. With a native move, the plan shows the implicit rewrites that the move makes, and the executor sends one move. With the staged strategy, the plan creates and verifies the new pool, prepares the draft of each dependent policy, and repoints the virtual server and publishes the policy in one native transaction only if that combination qualifies. Then it verifies the references and the traffic, moves the binding, and retires the old pool after the checks of coverage and drain. An iRule name that the code computes without enough analysis, or a known external writer that the plan cannot coordinate, blocks the plan where it can change behaviour.

**Each user in the preview.** For each user, the preview gives its owner and path, its source and coverage, how the target is found, and the handling. The catalogue gives evidence of how each native operation treats each class of reference.

**Acceptance.** The same rename against an archive preview and a qualified live path: a native move, a staged replacement, a member whose name follows its node, a swap with a temporary name that is in use, a short name that a new target shadows, a user in `/Common` that the writer cannot see, the publish or apply of a dependent policy, and a lost reply after the move but before the update of the name binding. The fixture proves the work and the refusals. A test on the device proves the real implicit rewrites and the effect on traffic.

| What refers to the object | Result |
|---|---|
| A configuration field | It gets the new name |
| A link with settings, such as a pool member or a profile with its context | It gets the new target. Its settings, keys and order stay. The footprint includes each whole object that the codec writes. |
| A name that comes from it, such as the name of a pool member | It gets the new name. Its key and links are calculated again. A node move changes the member keys in each pool that uses the node. The derived keys are checked for collisions, and they are in the readback and the footprint. |
| A published or applied policy | The plan changes the editable form and the active revision. A draft, a publish or an apply is an explicit step with its own evidence. |
| A managed iRule that [binds the name](policy-content.md#irules) | The iRule is rendered again. The check resolves the short names of each attachment context again, before and after the edit. A name that the new object can shadow blocks the plan. |
| Any other name in code | It blocks the plan until a person changes the code and calls `reviewed`. BIG-IP refuses to move or delete a pool that an iRule in use names, unless a short name also finds a different pool. The model never replaces the name as text, also with the locations from a parser: code that a person wrote stays theirs. |
| A name in a field that the catalogue does not describe, such as the pool of a policy | A native move changes it. After a copy, the field still uses the old object. Thus it blocks the plan in the same way. |
| Something outside BIG-IP | The graph does not know it. Mark the name as [published](naming.md#published-names). A known external user is part of the migration: a blocker or a named obligation, with the evidence that clears it. A review by a person records what it found. It does not replace the rewrite, the check or the authority to make it. |

`check` refuses a name that a different object also has. This rule also applies to a name that comes from a changed name. `check` also refuses a link that is not valid in the new partition.

### Delete

If a deletion is not safe, `check` gives every reason in one result:

| Reason | Meaning | What to do |
|---|---|---|
| In use | The listed objects link to it | Delete them in the same draft, or point them to a different object |
| Possibly in use | Its name is in code, or in a field that the catalogue does not describe | Examine the code, then call `reviewed` on the object that has it |
| Not proved | Some kinds or partitions that can use it were not read | Read them |

The parts of an object go with it, so the members of a pool never block its deletion. The model never deletes an object only because a deleted object linked to it.

The check uses a snapshot, and a person can start to use the object after it. Thus do the check again immediately before the write, and obey the rules to [retire an object](reconciliation.md). Do not rely on BIG-IP to refuse the deletion.

### The order of steps

A valid result does not make every sequence safe. For example, two pools exchange their names. A plan creates the two new names and then deletes the two old names. The names are the same, so the plan deletes the two pools. Thus each unit must be valid on the device in the state that the earlier units leave. A unit is a set of steps that commit in one native transaction. Most units hold one step.

| Case | Rule |
|---|---|
| A name is still in use | Wait until its owner has a new name or is deleted |
| A unique value is still in use, such as the address of a node or the destination of a virtual server | Wait until its owner releases it. If two objects wait for each other, the plan is blocked. |
| Names make a loop, as in an exchange | Move one object to a temporary name. The [naming policy](naming.md#naming-policy) supplies it. If there is no temporary name, the plan is blocked. |
| A new object has the name of a deleted object | Change the existing object. Its users never lose it. |
| That change includes a field that you can set only when you create the object | Replace the object: delete it and create it again with the same name, in one unit. This is an option, with costs, never the default. The catalogue marks each kind, driver and sequence that the lab qualified, and what a replacement loses, such as statistics, sessions, learning data or process state. A link that stays is not continuity of these. The preview shows each loss, and the plan needs an explicit permission for a loss, and for content that the program does not own or cannot read. For a kind, driver or sequence that the catalogue does not mark, block the plan. |
| A field must go back to a value that is not set | Three different operations, each in the model: **clear** the value, **reset** it to the built-in default, and **inherit** it from the parent again. No edit makes a field inherit again. In tmsh, `default` is stored as text. In REST, `null` is stored as `none`, and a PUT without the field stores the built-in default, not the value of the parent. Thus to inherit again, the plan replaces the object in the same way. It needs the full value of the child, the parent in effect, each other dependency, the before-image, and a fresh read. When the end state is not certain, the outcome keeps the before-image. |
| A deletion | Wait until the last user is gone. The virtual server goes first, then its pool, then the monitor. |
| Two objects each prevent the deletion of the other, as an LTM policy and its draft | Delete them in one unit |
| Code that names an object is also deleted, or is not used after the change | Do that step first, because BIG-IP refuses to delete an object that code in use names. |
| New objects link to each other | Create them first, and link them after that |
| The name of an object comes from a different object, as for a pool member | Copy it when the other object is copied |
| Two copies cannot exist, because of such a value | Use a native move, or block the plan until there is a maintenance step. This applies to every virtual server and node. |

One function calculates this order for one authority: the order from links in `bigip-object`, with the device rules of the planner, as the [layers](layers.md#how-the-code-moves) say. A script and the estate planner both call it, so they cannot give different orders. The same draft always gives the same steps.

BIG-IP checks the end state of a transaction, not each command in it. This is true of the driver and the sequence that the lab tested, not of every path. For example, one transaction can delete a pool before the virtual server that uses it. The plan uses this only where a unit is necessary: a replacement, or deletions that prevent each other. Elsewhere each unit holds one step, so a failure leaves a valid state. Inside a unit the plan still writes the steps in a safe order.

What a unit can hold depends on the driver and the kind, so the catalogue records it from tests. In version 21.1.0.4:

- tmsh holds a deletion and a creation of one name in one transaction.
- REST does this for an object, such as a monitor or a profile, but refuses it for one record of a data group.
- A replacement of a monitor must keep the type of its parent.
- Before the code claims that a replacement keeps something, a lab test reads it back and checks it at run time: the links, the statistics, the sessions and the learning data.

## Memory and lifetimes

**One view owns everything.** An object is only a view and a position in it. Links are also positions. Thus objects never hold each other, and there are no cycles that can leak.

- If you get an object two times, you get two equal values. Compare them with `==`, not by identity.
- If you keep one object, you keep its full view in memory. To keep it for a long time, keep the `ref` and find the object again.
- A binding that holds native memory releases one handle for each view, and never one for each object.

**Links do not use weak references.** A weak link fails if nothing else holds the pool at that time. Weak references are useful in two other places:

- A cache of older views for each device. Thus the cache does not keep them in memory.
- The release of a native view that the program did not close. Use `weakref.finalize` in Python, `Cleaner` in Java, `AddCleanup` in Go or `FinalizationRegistry` in JavaScript. This is only a protection. The program must still close the view.

Never use an object as the key of a weak map. Objects are temporary, so the entry goes away immediately. Use `ref` as the key.

| Language | What keeps the view | When it is released |
|---|---|---|
| Rust | The borrow checker, or an `Arc` in `Shared` | At the end of the scope, or with the last `Shared` |
| C++ | A `shared_ptr` in each object | With the last object or view |
| C | The caller | `bigip_view_free`. After that, every object and string from the view is invalid. |
| Python, Ruby, Go, Java, JavaScript | Any object from the view | By the garbage collector |
| Tcl | The program | `$view destroy`, which also removes its objects |

## In each language

The parts are the same in every language. The form is usual for that language.

| Language | Base | How to select by kind | `ref` as a map key |
|---|---|---|---|
| Python | Class `BigipObject` | `match` with `case ltm.Pool(name)` | Frozen dataclass |
| TypeScript | Union of classes | `o.is("ltm/pool")` or `instanceof` | A string with its own type |
| Java | Interface `BigipObject` | `switch` with `case LtmPool p` | Record |
| Go | Interface `Object` | `switch o := o.(type)` | Comparable struct |
| Rust | `Object<'v>` | `LtmPool::try_from(o)` | `Eq + Hash + Ord` |
| C++ | Class `bigip::object` | `o.as<ltm::pool>()`, an `optional` | `std::hash` |
| C | Struct `bigip_object` | `bigip_as_ltm_pool(o, &pool)` | Compare with `bigip_same` |
| Ruby | Class `BigIP::BigipObject` | `case o when Ltm::Pool` | Frozen value with `eql?` |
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

- An object is a small struct that you pass by value. You do not free each object.
- Strings belong to the view. `bigip_name` returns `NULL` for an object without a name.
- Every kind has its own struct. If you pass a pool where a virtual server is necessary, the code does not compile.
- The typed functions are `static inline`, in one generated header for each module. They call a small set of exported functions. Thus the binary interface stays stable when new kinds are added.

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

- Each kind has one struct type. A link returns the object and an error, as a usual Go call does.
- `Name()` returns `""` for an object without a name. `ObjectRef` implements `encoding.TextMarshaler`, so it can also be a key in JSON.
- The parent in an `ObjectRef` is text and not a pointer. With a pointer, two equal references are different map keys.
- `Close` is necessary only if the view holds native memory.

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

- A reference is a usual list, such as `{ltm/pool /Common/web}` or `{sys/global-settings}`. You can use it as an array key and with `eq`. Make it with `list`, because names can contain spaces.
- Each object is a command in its view. The view makes the command when you ask for the object for the first time. The same pool always gives the same command, so `$a eq $b` is correct.
- Tcl never collects objects. Loops do not add commands, because there is a maximum of one for each BIG-IP object. `with_view` destroys the view when its body ends, also after an error. Keep the `ref` if you use the object after that.
- A failed link gives the error code `{BIGIP INVALID bigip.view.not-loaded …}` or `{BIGIP NOT-FOUND …}`, for `try` and `trap`, as the [errors](errors.md#tcl) say.

### Other languages

- **TypeScript.** The test `o.kind === "ltm/pool"` does not narrow the type, because the kind of a generic object can be any string. Use `is` or `instanceof`. JavaScript compares objects by identity, so the view keeps one binding for each object that it gives out. Thus `===` is correct.
- **Java.** Objects and references implement `equals` and `hashCode`. The `switch` must always have a default case, because kinds are open.
- **Rust.** `Object<'v>` is `Copy`, and its lifetime ends with its view. Use `Shared` in async code and between threads.
- **C++.** Objects are values. They stay valid after the view variable goes out of scope.
- **Python.** The stubs give each link its own class, so `vs.default_pool` is an `ltm.Pool` to a type checker. Each field and link has its own property, because a class that finds names at run time accepts every spelling.
- **Ruby.** Objects are frozen, and they support `==`, `hash` and pattern matching. A view is `Enumerable`.

### How a binding calls the model

Rust builds the view one time and gives it to the binding as one message. The message holds every object with its values, links and positions. After that, the binding follows links without Rust. The message includes the names that the model found in code, but not the code.

- **Python** keeps the view and the draft in Rust, and sends each edit immediately. Thus Python reports an error on the line that made it.
- **Go** starts a new process for each call now, so it sends the view back with all the edits. `Check` and `Preview` report the first error. With [native sessions](async-calls.md#what-changes-in-the-bindings-now), Go keeps the view in Rust as Python does.

This message is private to one version of a binding and its library. Never store it, and never send it to a different program.

## How the Rust layers use it

```mermaid
flowchart BT
  object["bigip-object<br/>view, draft, references"]
  tree["bigip-conf-tree"] --> object
  model --> object
  device["device drivers"] --> model
  packs["modules"] --> model
  adaptor --> model
  planner["orchestrator"] --> model
  audit --> model
  execution --> model
```

| Layer | What it does with objects |
|---|---|
| Drivers | Return raw fields and text. They know nothing about links. |
| [Packs](shared-catalogue.md#sources) | Tell which fields are links, and to which kinds |
| Adaptor | Joins a driver and the packs. It returns a graph with its coverage and revision. |
| Application | Expands a document to a graph. Its objects have logical IDs and no names. |
| [Naming](naming.md#naming-policy) | Adds the names. No link changes. |
| Estate | Holds one graph for each authority. Links between devices use native keys. |
| Planning | Compares a draft with its view, and changes the difference to [steps in a safe order](#the-order-of-steps) |
| Audit | Makes the same comparison, and reports it |
| Execution and journal | Store native keys and values, and never a `NodeId` |

The service graph and the observed configuration have the same type. Thus the planner and the audit always agree on what a difference is.

Do not give a typed object its own copy of its name, and do not store a link as text. A second copy is the reason that a rename can miss a user.

## Limits of the library

- **Languages.** Linked objects are available in Rust, Python and Go.
- **Kinds.** There are typed objects for virtual servers, pools, pool members, nodes and iRules. All other kinds are generic objects.
- **Sources.** You can load a view from text, a UCS archive or iControl REST. You cannot load a view through tmsh or SSH, and you cannot load one object by its name.
- **No writes.** The library gives the steps of a plan. It does not write them to a device.
- **Code.** A draft cannot change code. If code blocks a rename, use two plans and change the code between them.
- **Short names in code.** The model resolves them when it builds the view, and a draft does not resolve them again. Thus `check` does not see a new meaning that comes from the draft. This can occur if the draft moves a virtual server, attaches an iRule or adds an object with a nearer name.
- **Defaults.** A preview of a new object shows only the fields that you set. BIG-IP adds the other values.
- **Changes on the device.** The library does not see a change that occurs between the read and the plan. Read the device again immediately before you use a plan.
- **Accounts.** Do not use `whole` with an account that sees only some partitions.
