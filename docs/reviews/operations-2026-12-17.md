# Review of operations on objects

Date: 2026-12-17. Scope: how a change goes from a [draft](../design/object-model.md#changes-to-objects) to the device, for every kind of operation, not only renames. Read against [object-model.md](../design/object-model.md), [shared-catalogue.md](../design/shared-catalogue.md), [layers.md](../design/layers.md), [naming.md](../design/naming.md), [planning.md](../design/planning.md) and [reconciliation.md](../design/reconciliation.md). The code read was:

- `bigip-model` (`order.rs`, `ltm.rs`, `lifecycle.rs`), `bigip-device` (`objects.rs`, the tmsh `Writer`), the protocol's `plan`;
- the `bigip-object` crate of bigip-conf-tree-rs;
- the catalogue repository.

The questions:

- Does the adaptor generate all the work that one operation needs underneath, from conf-tree and the catalogue?
- Is the design solid for all the operations a user will make?

The planner tests ran: all pass, including 40,000 random drafts. Behaviour of BIG-IP 21.1.0.4 was checked on the lab device in a throwaway partition, with no save. The device was left as it was found. The raw results are in the private evidence. This page gives only the conclusions.

## Verdict

**Rename, the original question.** Rename is planned well and executed nowhere.

- `order::plan` handles a lot:
  - renames by native move, or by copy, repoint and delete;
  - followers, such as pool members after their node;
  - swaps, with temporary names;
  - unique values that must be released first;
  - code that names an object.
- The random test proves the result ends as the draft says.
- Nothing turns its steps into REST or tmsh. The caller supplies `can_move` by hand. Nothing reads which kinds BIG-IP can move, or whether the device allows moves.

**Wider, the design is a correct ordering core with three missing pieces.**

1. **The facts.** The model's schema is written by hand. It covers five kinds and 24 fields, and has no list of users for any kind. So a delete or a copy-rename after a partial read is always `NotProved`.
   - The design's captured, reviewed and compiled catalogue layers do not exist. Neither conf-tree nor the catalogue feeds the planner.
   - The device itself publishes most of the needed facts, in its command schema and its object schema. Nothing reads them.
2. **The vocabulary.** A step can create, move, change or delete one object, with the whole value of each field. It has no way to say:
   - replace this object under the same name;
   - add one entry to a list;
   - expect the device to create or delete a companion;
   - these steps must commit together;
   - ask the device to validate first.
   Several BIG-IP behaviours below cannot be planned without these.
3. **The bottom half.** layers.md designs the path from preview to receipt, the per-driver codecs, `qualify`, the switch and apply cycles. The code has typed writes (`lifecycle.rs`, `objects.rs`, the tmsh `Writer`) that are not connected to the planner or to a view.

Six rules in the design pages are contradicted by the lab or are too strict. They are listed in [Rules to change](#rules-to-change).

## What BIG-IP 21.1.0.4 does

Seen on the lab device. Facts that were already in the design pages are not repeated.

- **Companions.**
  - A virtual server creates its virtual address, and a change of destination deletes the old address and creates the new one.
  - A virtual address that was created explicitly, with the default `auto-delete`, is still deleted with its last virtual server.
  - A pool member given by address creates a node named by the address. The node stays after the pool is gone.
- **Inheritance.**
  - A child profile that does not set a field follows its parent at once, and **the child's generation does not change**.
  - Once a child sets a field, it keeps the value when the parent changes, and also when the child gets a different parent.
  - No edit makes a field inherit again:
    - tmsh `default` stores the text "default";
    - REST `null` stores `none`;
    - a REST PUT without the field stores the built-in default, not the parent's value.
  - Only a new object inherits. A delete and a create of the same name in one transaction does it, in tmsh and in REST, while a virtual server uses the profile. The virtual server keeps it.
- **Fields fixed at creation.**
  - Some fields are refused on modify by the command syntax: node address, virtual address, and monitor parent.
  - Others are refused by state: a data group's type cannot change while it has records.
  - A monitor can be replaced under the same name in one transaction while a pool uses it, if the new parent is the same monitor type.
- **Lists.**
  - The iRules of a virtual server have no add or delete in tmsh; the list is written whole and its order is kept.
  - Persistence accepts only `none` and replace-all.
  - Profiles accept add and delete.
  - In REST, PATCH of `members` or `records` with one entry removes the others, while PUT without `members` keeps them.
  - So "the same verb" means different things for different fields and drivers.
- **Validation lives in the device.**
  - Profile stacks are checked by the device's code, not by any table: a protocol against its profiles, cookie persistence without HTTP, two client SSL profiles with one server name. An iRule event that needs a profile is checked too.
  - A tmsh transaction with `validate-only` gives the device's answer and leaves nothing behind.
- **Deletes.**
  - An unattached iRule blocks nothing. Once attached, every object it names (data group, SNAT pool, virtual server, pool) is protected.
  - A folder or partition with contents is refused, and there is no recursive delete.
  - A published LTM policy and its draft each block the other's deletion. They can only go together, in one transaction.
- **Native copy.** `copy-from` makes a draft copy of an LTM policy. A kind that cannot be moved can still be copied natively.
- **Generations.** An operational change, such as a member set to disabled or a virtual server enabled, raises the object's generation.
- **Route domains.**
  - Addresses are shown relative to the partition's default route domain.
  - The same node reads `10.0.0.1` or `10.0.0.1%2911` depending on the partition's setting. The node's name never has the `%`.
  - A route domain could be deleted while a node still used it (seen once, not repeated).
- **Transactions.**
  - Folder and partition creates, a config merge and `create-draft` do not break a tmsh transaction. Whether they ran inside it or at once is not proved.
  - A REST transaction with a folder, a partition and a pool commits.
  - A REST transaction that deletes and creates the same object commits. An earlier note of a refusal was about one record of a data group.

Not checked, because each needs the owner's yes or a second device:

- native `mv` on 21.1.0.4 (needs `mcpd.mvenabled`; the 21.1.0.1 results are in the evidence);
- sync scope across lab1 and lab2;
- iApp strict updates;
- files, certificates and keys.

## Each operation

"Model" is bigip-object with `ltm.rs`. "Plan" is `order::plan`. Nothing is executed for any row.

| Operation | What it needs per kind and field | Model and plan today | What to change |
|---|---|---|---|
| Create | Required fields; fields only at creation; defaults; parent kind; scope of each link; folder must exist | Order of creates and links | Required and scope refusals in `check`; a folder as an object; device validation before commit |
| Change a field | Fixed (by syntax or by state); read-only; write-only; none vs default vs unset; mutually exclusive groups | `fixed` on two fields gives `OnlyAtCreation` | Field classes; plan a replace for a fixed field (see [a wider step](#a-wider-step)) |
| Change a collection | Ordered list, set or map with settings; the edit verbs per driver; whole-list fields | `link` replaces the field | Entry edits in the draft (`insert`, `remove`, `move_entry`, `set_settings` from layers.md); the codec chooses the verb, and widens the footprint when only a whole write exists |
| Parts | Part identity, naming, order | Pool members only | Generated from the catalogue: records, policy rules, firewall rules, access items |
| Inherit | Parent link; which fields a child set; effective values | Not modelled | A view gives the effective value and whether it is set; `inherit(field)` in the draft plans a replace; the fence covers the parent chain |
| Delete | Users of the kind, all links reversed; links the device does not protect; cascade; companions deleted with it; mutual users | In-use and text checks; no users list, so partial reads fail | Users generated as the inverse of all links; protected or unprotected per link; mutual deletes in one unit |
| Rename and move | Native move per kind and the device setting; native copy per kind; unique keys and their scope; names in code and text | Strong ordering; `can_move` from the caller | `can_move` from the catalogue and the device's setting, never changed by the plan; a native copy where it exists; offer a reviewed rewrite of text instead of only blocking |
| Replace | Same name in one unit; users kept; what is lost (statistics, sessions, learning) | Blocked | A `Replace` step, opt-in per kind, with its effect in the preview |
| Companions | Which kinds the device creates or deletes, and when | Not modelled | Expected effects of a step, so readback does not call them drift, and the plan never deletes a companion that another object still needs |
| Names in code and text | iRules, LTM policy actions, GTM names of LTM virtual servers, other links the device does not protect | Words split from iRule text | The tcl-irules extractor that conf-tree's older graph already uses; the planner checks unprotected links itself |
| Scope | Partition and `/Common` rule; default route domain; device-local vs synced; floating | Partition rule only | Normalise addresses to an explicit route domain in the view; record each partition's default; sync scope per kind and field |
| Content | Bodies, files, certificates and keys, apply cycles | Not modelled | As layers.md designs it: staged by digest, apply cycles as data |
| Operational state | Which fields an operator changes | Not modelled | Field class `operational`; compare managed fields, not only generations |
| Transactions | What each driver can hold in one unit; validate-only | Not modelled | Units and barriers in the plan (see below) |
| Copy identity | Unmodelled, secret and opaque fields must survive a copy | Unmodelled fields kept as text only | Copy from the full native object; refuse when a secret cannot be copied |

## Rules to change

Applied the same day:

- Rules 1, 2 and 6 in [object-model.md](../design/object-model.md#the-order-of-steps).
- Rules 5 and 6 in [layers.md](../design/layers.md#fences), in the fences section and the tenant section.
- Rule 3 in the tmsh `Writer`, with a test.
- Rule 4, which is in the private evidence only, was corrected there.

1. **"Each step must also be safe alone"** (object-model.md, order of steps). A published LTM policy and its draft can only be deleted together. A replace under the same name is only safe inside one transaction. Change the rule to: *each unit must be safe alone*. A unit is a set of steps that the plan marks as one native transaction. The device checks the end state of a transaction, so order inside a unit does not matter to it, but the plan still writes it in a safe order.
2. **"A change to a field that you can set only at creation blocks the plan, because a replacement interrupts the users"** (object-model.md). This is not true in one transaction. The device keeps the users of a monitor or a profile replaced under the same name. Make replace a step that a kind allows, and show in the preview what a replace loses, such as statistics, sessions or learning data. Block only for kinds that the catalogue does not mark as replaceable.
3. **The tmsh transaction filter** (`managed/tmsh/change.rs`) allows only create, modify and delete. The lab shows that `publish` and `create-draft` work inside a transaction, and that folder and partition creates do not break one. Nothing yet shows `mv` inside one. Generate the allowed commands from the catalogue instead of a fixed list. Then test which of them ran inside the transaction.

Applied: `publish` is allowed, because a fence conflict on 21.1.0.4 stopped a publish together with the rest of its transaction. `mv`, `cp` and the others stay out until a test proves they wait for the commit.
4. **REST transactions refuse a delete and a create of the same name.** That holds for one record of a data group, where it was first seen. It does not hold for whole objects: a monitor and a profile were replaced in one REST transaction. Record it per kind, from tests.
5. **Fences and generations.**
   - A child's effective value changes when its parent changes, and its generation does not. A fence on the child alone misses it, so the fence must cover the parent chain.
   - An operator's disable raises the generation. A fence or a stale-baseline check on generations alone then refuses a plan for a change that reconciliation says to ignore. The check must compare managed fields when a generation moved.
6. **Addresses compared as text.**
   - The same node can read with or without `%id`, depending on a setting of its partition. Unique keys, diff and identity must use a normalised address with an explicit route domain.
   - A change to a partition's default route domain changes the text of every address in it, but changes no object.

## AFM firewall and NAT rules

Checked the same day on the lab device, with AFM provisioned in the running configuration only, then a rollback to the clean snapshot.

**The cycle.** AFM has no apply of a policy. A daemon of the device compiles every firewall and NAT rule into one set, then deploys it to the data plane. Both steps start by themselves after each commit, and each can be switched to on demand. The design had only a placeholder for such a cycle. [layers.md](../design/layers.md#apply-cycles) now has:

- an owner that is the device, not a policy;
- two phases, each with its mode;
- the markers and the `run` operations of each driver;
- the lab facts, and what the readback waits for.

The facts that shape it:

- A change returns before its rules are in effect. The deploy ends a few seconds later.
- A change of a shared address list changes what every policy using it enforces, without changing the generation of any policy.
- One transaction gives one compile.
- A `run` with nothing pending is refused, so a lost reply is resolved by reading the state, never by a second `run`.
- What stays in effect after a failed compile is still unknown. A failed state stops the run until it is tested.

**The rules.** [policy-content.md](../design/policy-content.md#firewall-policies) now gives the representation:

- Each rule is a part whose name is its identity and whose place is its order.
- A rule is one of two variants: a match rule, or a rule that uses a rule list. The device refuses a mix.
- Criteria are typed sets.
- Shared lists are linked objects.
- Order edits are written as placements, never as a partial REST list.
- Contexts are evaluated in a fixed order that a read-only view shows.
- Staged to enforced is a mode control.

**Code gaps found.**

- bigip-conf-tree keeps the rules of a firewall policy as plain text. Only rule-list rules are parsed.
- On the same configuration, its object graph had no edge from a policy rule to its address list, port list or rule list. It also had none from a virtual server to its enforced or staged policy. The device refuses to delete each of these targets. A delete or rename check built on that graph would wrongly say that nothing uses them.
  - Fixed the same day in bigip-conf-tree, uncommitted. The graph now links the rules of firewall policies, the global rules, the management port and NAT policies to their lists, rule lists and translations. It also links each virtual server, self IP, route domain and the global rules to their enforced and staged policies, and to their NAT policies. A test covers each link, and the lab configuration now gives every edge.
  - A copy made with `copy-from` does not record its source in the configuration, so there is no link to draw. Whether the device still protects the source was not tested.
- The planner's model has no firewall kind. `lifecycle.rs` lists the policy as one opaque kind.
- tmsh answers a `mv` of a firewall policy or address list with "Authorization Error … doesn't have access", even as admin. No such command exists. The error classifier must not read that text as a missing permission when the catalogue says the verb does not exist for the kind.
- REST PATCH of a policy with one rule deletes the other rules, as with pool members and data group records.

## Proposed design

### One catalogue of operation facts

Build the three layers that shared-catalogue.md describes, for operations as well as fields.

- **Captured:** the device's command schema and object schema for the target build, read by a tool. Both are needed.
  - The command schema says which verbs set a field and which list edits exist.
  - The object schema says which links cascade or protect, which kinds move, which are local or floating, and which fields are secret or ordered.
  - Where they disagree, the command schema wins for what a driver can send.
- **Reviewed:** the facts no schema holds.
  - Companions; replace safety; what a replace loses.
  - Unprotected links; names in text; profile-stack rules as tests.
  - Fixed-by-state rules; route domain display.
- **Compiled:** one file with a digest. `bigip-object` generates its `Schema` from it, in place of `ltm.rs`.

Per kind and field, it holds:

| Level | Facts |
|---|---|
| Kind | Movable (and the device setting); native copy; replaceable and what is lost; companions the device creates and deletes; cascade; parts and their naming; unique keys with their scope; sync scope; floating; module; transaction class per driver; apply cycle |
| Field | Class (managed, operational, device, write-only, secret); required; fixed (by syntax or by state); default, none and unset forms; collection shape (list, ordered list, set, map with settings); edit verbs per driver; link targets, scope rule, and whether the device protects it; inherited through which link |

The public pack and a private pack follow the rule already in shared-catalogue.md: the private pack only adds.

### A wider step

Keep `order::plan` and its proofs. Widen what goes in and out:

- **Edits.** `Change` carries field edits: set, clear, and entry edits on collections. The codec turns an entry edit into the driver's verb, or into a whole-list write with a wider footprint when no verb exists.
- **Replace.** A same-name delete and create in one unit, for a fixed field, for `inherit(field)`, or for a type change. The plan chooses it only when the catalogue allows it for the kind. Otherwise it blocks, as now.
- **Units.** The plan groups steps into units that commit together. A unit is the smallest group that is safe alone:
  - a mutual delete;
  - a replace;
  - a swap by native move;
  - a switch from layers.md.
  Units are ordered by barriers, such as a staged body before the switch that uses it, or an apply before the attach.
- **Expected effects.** Each step lists what the device will do by itself: create or delete a virtual address, create a node, add a WAF profile. Readback checks them, and the planner sees a companion that another object still needs.
- **Preflight.** Before commit, the executor sends each unit to the device with `validate-only` where the driver has it. The device's own profile-stack rules then refuse a bad plan before any change. The model does not copy those rules. It records refusals seen in tests so that `check` can warn early.

### The executor

layers.md already designs this. The missing link is the codec from a step to native operations, generated from the catalogue:

- `Move` becomes `mv`, `copy-from` or copy, repoint and delete.
- `Replace` becomes a delete and a create in one transaction.
- Entry edits become the driver's verbs.

Readback compares managed fields and expected effects. `qualify` reads `mcpd.mvenabled` and never changes it. The typed writes now in the code (`lifecycle.rs`, `objects.rs`, `Writer`) become codecs of this path, as layers.md already says.

### Questions for the owner

- **Replace by default or by approval?** A replace loses statistics and, for some kinds, sessions or learning data. Proposal: a kind marked replaceable is planned with a replace, and the preview lists what is lost. A kind without the mark blocks.
- **Rewrite names in code?** Today a name in an attached iRule blocks the rename. Proposal: the plan offers a rewrite of the iRule as a reviewed edit in the same unit, never automatically.
- **`inherit(field)` in the draft API.** It needs a replace of the object. Proposal: add it, with the replace shown.

## Order of work

1. Capture the two schemas for 21.1.0.4. Today the object schema exists only for 21.1.0.1. Then build the compiled catalogue and generate `Schema`. This alone fixes the `NotProved` on every partial read.
2. Field classes, collections with entry edits, inheritance and normalised addresses in `bigip-object`.
3. Units, `Replace`, expected effects and `can_move` from the catalogue in `order::plan`. Extend the random test to cover them.
4. The codec and executor for LTM over tmsh and REST, with `validate-only` preflight. Generate the tmsh transaction filter from the catalogue.
5. Make the loader add each partition's default route domain to addresses, as object-model.md now says.
6. Parse firewall policy rules in bigip-conf-tree with the same typed rule value as rule lists. The generated model still keeps them as text, although the graph now follows their links. Then give `bigip-object` the firewall kinds and their links.
7. Run the lab comparison for every operation in the table on 21.1.0.4. Then add native `mv`, sync scope, iApps and files, each with the owner's yes for the lab changes they need.
