# Naming, ownership and adoption

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Workspace](workspace.md) · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Object model](object-model.md) · [Shared catalogue and bindings](shared-catalogue.md) · [Planning rules](planning.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

Users keep their names. The planner tracks each resource by a logical ID and treats its BIG-IP name as data. An estate can have inconsistent names, more than one deployment tool and years of history. You can manage such an estate and rename nothing.

## Keep object identity separate from ownership

The model identifies the object. The planner binds an application role to that identity and records a [claim](../glossary.rst#term-Claim) for the managed fields. Adoption compares observations with expectations before establishing the claim.

<a id="naming-flow-diagram"></a>

<!-- diagram: linked observation-flow -->

![A view supplies identity evidence. A draft can propose adopted or renamed resources before execution.](../guides/observation-flow.svg)

[Read object identity in the model](object-model.md#identifiers) · [Read objects with the Python adaptor](../../bindings/python/docs/adaptor.md#read-an-object-and-follow-its-links) · [Diagram source](../guides/observation-flow.dot)

<a id="naming-worked-example"></a>

Run the SCF example with the Python binding installed. It prints a listener, the referenced pool and monitor settings, and the DNS objects.

```bash
python bindings/python/examples/adaptor/archive.py scf fixtures/archive-objects.scf
```

## Identity

| Identity | Example | Rules |
|---|---|---|
| Logical ID | `payments/checkout/backend{cohort=green,site=east}` | It contains the owner, application, component and dimension values. It is stable for the life of the resource. It is never parsed from a native name. |
| Placement | `payments/checkout/entry{site=east}` on `east-t1-a` | It identifies a logical instance on one configuration authority. The deployment key scopes the logical ID. |
| Native key | `{authority, kind, name, parent}` | It identifies one writable object. Conflict checks, claims and fences use it. It is an [object reference](object-model.md#identifiers) and the authority that the object is on. |
| Labels | `{tier: gold, site: east}` | Free-form keys for selection and naming. A label is never an identity. A label alone is never a permission. |

A logical resource can have more than one placement. A **name binding** connects one placement with one native key at a given revision. Keep the name source, the rule, the ownership evidence and the previous revisions that a rollback uses.

Two T1 peers that you configure independently have separate authorities, bindings and baselines, also at an identical path. A synchronised group has one binding, with a designated writer and convergence evidence for each necessary member. A change of the active peer alone never renames anything.

Keep one native resource record for each canonical key across deployments. Any number of placements can refer to it. A managed object has one designated lifecycle owner. [Ownership claims](#shared-writes) describe who can change its contents.

```json
[
  {"authority": "east-ltm", "kind": "ltm/pool", "name": "/Payments/checkout/backend-green"},
  {"authority": "east-ltm", "kind": "sys/global-settings"},
  {"authority": "gtm-global", "kind": "gtm/wideip/aaaa", "name": "/Common/checkout.example.net"},
  {"authority": "gtm-global", "kind": "gtm/server/virtual-servers", "name": "/Common/checkout",
   "parent": {"kind": "gtm/server", "name": "/Common/dc-east"}}
]
```

- The kind is an open string from a [module pack](application-schema.md#module-packs). A and AAAA wide IPs for one name are separate kinds, so they have separate keys.
- A child object includes its parent. Two GTM servers can each list a virtual server with the name `/Common/checkout`.
- The name is always full. Most names are paths that contain the partition and the folders, if any. Some names are [bare, and settings have no name](object-model.md#what-an-object-is). The partition is never stored as a second field.
- Folders scope names in an authority. Route domains scope addresses, but they do not separate names. Thus two virtual servers in one folder must have different names, also in different route domains. See [names, folders and partitions](object-model.md#names-folders-and-partitions).
- An environment is not part of the native key. Two environments on one device, such as a test and a UAT environment, must have different folders or names.
- Two independent declarations of the same native key conflict. Report the two logical IDs. Explicit references and approved contributions to the same shared object are permitted. A matching name alone never makes an object shared.
- The pack declares the kinds that share a namespace. It also declares the length and character rules for that device version. Names are case-sensitive. Normalise the spelling of paths and addresses, and nothing else.

## Naming policy

A naming policy renders names for new resources and recognises names that already exist. It is a versioned input to the plan. The planner selects a name in this order:

1. The explicit `name` of the component.
2. The name in the existing name binding.
3. The first naming rule that matches.
4. If there is no name, validation fails. There is no built-in default convention.

```yaml
naming:
  version: 3
  rules:
    - id: east-legacy
      match: {site: east, kind: ltm/virtual}
      path: "/Common/VS_{application.upperAscii()}_{port}"
    - id: tenant-cohort
      match: {has: [cohort]}
      path: "/{owner}/{application}/{component}-{cohort}"
    - id: tenant
      path: "/{owner}/{application}/{component}"
  temporary: "{path}_moving"
  recognise:
    - id: east-legacy
      kind: ltm/virtual
      pattern: "^/Common/VS_(?<app>[A-Z0-9]+)_(?<port>[0-9]+)$"
      labels: {application: "app.lowerAscii()", port: "port"}
```

**State.** The Rust `NamingPolicy` trait is there, with the `render` and `recognise` operations of this section. `names_for_placement` names a native document after placement, and `Document::with_names` uses the names. The reader of the YAML rules, temporary names and the comparison with other deployments are open. The transaction itself refuses to change an object of another owner.

Placeholders use the [expression language](planning.md#how-to-write-an-extension) of the planner. They can read the logical ID, dimensions, labels and normalised fields. If the convention of an organisation is in an IPAM, a CMDB or a naming service, register a `NamingPolicy` extension instead.

- A missing value is an error. A name that is too long or contains an invalid character is also an error. Only an explicit rule can make a name shorter, such as a fixed-length prefix with a digest.
- The planner renders names after placement, because site and device labels can affect the name. Compare the results with each other, with all other deployments on the authority and with the observed inventory.
- Patterns use a linear-time regular expression engine. Recognition returns candidates and labels with the matching rule. If there is more than one match, the result stays ambiguous until a person or a more specific rule decides.
- If a rule that renders names and a rule that recognises names share an ID, validation renders sample names. It then makes sure that recognition of these names gives the same labels.
- `temporary` names an object for part of a plan, for example while [two objects swap names](object-model.md#the-order-of-steps). It must not match an existing name. Without this rule, a plan that must have a temporary name is blocked.
- A policy can make its rules mandatory, give a warning when names differ, or ignore the difference. It can never rename an existing object as a side effect.
- **`render` and `recognise` are two operations.** `render` is a typed function of the logical ID, the component and kind, the owner, the deployment, the authority and the folder that it permits, the dimensions, and declared dependencies such as an allocated address. It gives a proposed native key, with the rule ID, the version and an explanation. `recognise` gives evidence and possible brownfield matches. A match gives no ownership.
- **An explicit name that differs** from an existing binding is a naming conflict, or an explicit rename proposal.
- **Generations.** A versioned rule for generation names stages a physical copy, while the logical identity and the published users stay visible.
- **Internal names.** The names of locks, fences and temporary files are a setting of the authority, with defaults. They are not part of the convention of the customer, but the preview shows their scope.
- **Dependencies are data.** With `VS_<site>_<vip>_<port>`, and an IPAM that needs a description at reservation, the reservation uses the stable allocation ID, and the BIG-IP name is rendered after the address is verified. An update of the name in the IPAM is a separate operation. Validation finds cycles when names also go to DNS, certificates or published labels.

### How to change names

A new policy version applies to new name bindings. Existing resources keep their names. `explain` lists the names that are different from the current rule.

A rename is a separate request. Make it as one change to a [draft](object-model.md#rename). The preview chooses a [qualified strategy](object-model.md#rename). With the staged strategy, which is eligible only when each stage qualifies, the plan does these steps:

1. Create the object with its new name.
2. Move the references.
3. Make sure that the result is correct.
4. Retire the old object.

If two objects swap names, one of them [gets a temporary name](object-model.md#the-order-of-steps). Some kinds cannot exist under two names at the same time. An example is two virtual servers with the same listener address, port and traffic scope. The plan must then have a maintenance step, or it is blocked.

BIG-IP can also move some kinds natively, mostly in LTM. In one step, the move renames the object and updates the virtual servers and LTM policies that use it. The `mcpd.mvenabled` setting controls the move, and the default is off. F5 describes the move as experimental, and warns that it can lose statistics and interrupt the GTM service. BIG-IP refuses the move while an iRule in use names the object. Use the move only if the administrator set it to on. Never change that setting as part of a plan.

Some words cannot be names. For example, tmsh rejects an LTM policy rule with the name `all`, because `all` is a keyword. The pack lists the reserved words for each kind. The planner compares names with this list before it makes a plan.

iRules, LTM policies and data groups can hold names as text. Extract the literal references and list them for review with the change. A managed iRule can [bind its names](policy-content.md#irules) to components, so a rename updates the rendered source.

A name that the code computes at run time, such as `pool "pool_$host"`, stays an unknown reference. It blocks the rename or retirement of each object that it can match. To remove the block, declare the set of possible names with `may-use`.

### Parts

[Parts](application-schema.md#parts), such as access policy items and agents, get their names from their component. The pack supplies a pattern for each stored part, such as `{component}_act_{part}`. A naming rule that matches the kind of the part can override this pattern. Adopted parts keep their existing names. This includes names that the BIG-IP policy editor generated.

### Published names

Some names are an interface with a system outside BIG-IP. These are examples:

- A policy server requests a PEM policy by name.
- A login script assigns a resource.
- A monitoring tool polls a virtual server.

Set `published-name` on the component to the system that uses the name. The owner of that system must then approve a change or a retirement of the name. This rule applies also when no BIG-IP object refers to the name.

## Labels

Labels can come from inventory, a CMDB, recognised names, device metadata or the application document. The policy lists its sources in order for each label key. If two sources of equal rank disagree, the label stays unresolved.

Record the source with each value. Any person who can create an object can select its name and description. Thus labels from those sources can select and group resources, but they cannot give access. Permission and ownership rules accept labels only from sources that are marked as trusted.

### How to match devices across sources

A CMDB can list hostnames while discovery returns serial numbers. Each inventory source declares match keys, such as a serial number, a management address or a normalised hostname. The policy ranks the sources for each field. The planner reports these conditions:

- records with no match
- records with more than one match
- disagreements on a mandatory field

They block only the affected targets. After a match, a device keeps its stable ID through a hostname change.

## Ownership

Ownership decides which deployment can change a resource. A matching value, name or label is not ownership. Drivers report what they observe. An `OwnershipProvider` then interprets that evidence with the records of the execution store.

| Provider | Applicable to | Limits |
|---|---|---|
| Ledger in the execution store, which is the default | All kinds, also objects with no spare field. It leaves nothing on the device. | Other tools cannot see it. Make a backup of it with the store. |
| `metadata` entry | Virtual servers, virtual addresses, pools, nodes, SNATs, iRules, wide IPs, GTM pools, GTM servers and data centres | Many kinds have no `metadata`. Examples are virtual servers of a GTM server, TCP monitors, HTTP profiles, access profiles and firewall policies. |
| Token in `description` | Kinds without `metadata` whose descriptions are free to use | Tickets or notes often use this field. Keep all other text. |
| Partition or folder | Tenants that own everything in a folder | It is coarse. An exclusion list is necessary for shared objects. |
| `appService` and other tool markers | Detection of objects that another tool owns | It shows another owner. It never gives ownership. |
| CMDB or other external record | Organisations with an authoritative register | It must support a conditional claim, or you must use it together with the ledger. |

A policy selects one authority for write decisions. Any number of other providers can supply evidence that supports the decision. Return `owned`, `unowned`, `owned by another` or `unknown`, with evidence. A disagreement is a conflict and blocks writes. If a marker is on an object, write the marker in the same checked change as the object. Exclude markers from value comparison and drift.

### Shared writes

An ownership claim records the native key, owner deployment, logical ID, scope, approval, evidence and revision. The claim stays after the run. The designated owner controls adoption, shared use, replacement, rename and deletion. This owner can hold an exclusive content claim, or approve separate claims on parts of the object. Before a lifecycle change, examine all contributors, readers and kept revisions. A contributor cannot delete the object that contains its part.

These rules apply to the scope of a claim:

- Express a content scope as a path of canonical field IDs and stable map or table keys. Never use list positions. For example, `records["api.example.net"]` is one entry.
- Resolve aliases first. Two paths overlap if they are equal, or if one is an ancestor of the other. A claim on the full object overlaps every path.
- If grants to different owners overlap, reject them atomically across deployments.
- A [listed edit](application-schema.md#fields-left-out) requests only the paths that it changes. Examine explicit removals also.
- To replace a complete collection, you must have its full scope. To change the order of entries, you must own the field or the sequence that sets the order.
- An import or a borrowed reference gives read access only.

The journal has these claims for a full object and for an entry that a workload made, such as a virtual server of a DNS server. It checks both before a write. It has no claim on a single field yet.

Keep the grant separate from the temporary **write footprint** of the run. An adaptor declares the smallest unit that it can update conditionally and compare after the write. The unit includes all coupled fields. Use one entry as the footprint only if that entry has independent protection. Otherwise, let one writer at a time use the full native key, and use a fenced merge that loses nothing. If neither is possible, send the changes through the designated owner or block them.

For a shared table, save the presence, the value and the verified after-image of each claimed entry. Under the necessary footprint, do these steps:

1. Read the object again.
2. Examine the claim revision, the affected values and all prerequisites of the decision.
3. Merge into that new version of the object.
4. Put a fence on that version at commit.
5. Make sure that unrelated entries did not change.

If the fence fails, a new inspection is necessary. Never send an old replacement again.

During rollback, apply the inverse only to the entries of the run that still match its verified effects. Keep the changes that are outside the scope. Each of these conditions blocks the affected inverse and protects its dependencies:

- a changed claim
- a conflict on an entry
- an incomplete read
- no proof that the merge is safe

Use this rule in [recovery](reconciliation.md#step-and-rollout-semantics), also if the device must have a write of the full object.

## Adoption

The normal brownfield path is discover, propose bindings, review, claim the selected fields, and manage. Explicit names, shared objects, the ownership of a third party, unknown fields and implementations that were selected before all stay. A resource can be borrowed, delegated or managed, with a checked handover between them. For greenfield work, a versioned starter pack expands a listener, a pool, members, a monitor and optional TLS on one device or an HA pair. Its naming and release defaults can be overridden, and it shows the expanded graph. The starter can be opinionated. The estate and the adaptor give the qualified options and the facts.

Adoption lets the planner manage an existing resource and does not change the configuration of the resource.

| Step | Result |
|---|---|
| Discover | Read the selected scope from live devices or an archive. Include the reference graph and the gaps in coverage. |
| Recognise | Apply naming rules, references, labels and inventory to suggest an application, a component and dimension values. |
| Review | Report suggested bindings, ambiguous matches, shared objects, other owners, unmodelled fields and differences from the desired state. Accept corrections as an explicit mapping file. |
| Claim | Record ownership with the observed revision, the actor and the approval. This is a store transaction. A marker on the device is a separate change with its own preview. |
| Manage | Start in observe-only mode if you prefer. Select the managed fields, then let the planner change them. |

- Discovery and review work offline, and write access is not necessary. An archive can support a review. A claim must have a live observation of the same object.
- An adopted object keeps its name, its unmanaged fields and its place in shared structures.
- The list of managed fields is a limit. The preview refuses a change of another field by the same owner, with the names of the fields (`bigip.ownership.unmanaged`), and nothing is sent. A change of an entry is a change of the field that has it, so `members` includes each member of a pool. A delete of the object needs the full object.
- An empty list is the full object, with no limit. This is also the meaning of an old record with an empty list, and of a record for an object that the library created.
- To add fields, review the object and adopt it again with the new list and the view of the review. The adoption is refused without that view, if the view did not read an added field, or if the object changed after it. A shorter list needs no review.
- If another program deletes the object, the owner can make it again with the fields in its list. For other fields, it must first `relinquish` the claim. The claim keeps the ID of the run that made the object. Only the revert or the compensation of that run can delete the object, and the adoption stays. A new adoption removes the ID, because it takes the object as it is.
- Adoption proves ownership only. The first change must still have a complete before-image and a qualified inverse.
- The designated owner adopts a shared object once. First list all consumers, also those that are outside the selected scope.
- When you retire an application, its adopted objects stay by default. A separate approval is necessary to delete them.
- `relinquish` ends management, removes the marker, if any, and leaves the object and its configuration in place. It is refused while a run is active or while a kept rollback uses the object.
- The two owners must approve a transfer. One store transaction can move ownership that is only in the ledger. An external marker must have a [recoverable handover](api/intent.md#inventory-and-relationship-consistency).

## How to work with other tools

Many estates already use AS3, iApps, Terraform, Ansible or scripts. The planner can operate together with them in three ways.

| Arrangement | Management mode | Effect |
|---|---|---|
| The tool keeps its objects | Borrowed or observe-only | The planner can depend on the objects and examine their readiness. It never writes to them. |
| The planner decides and the tool deploys | Delegated | A registered deployer sends the changes as a [bundle](planning.md#bundles). |
| The planner manages the objects | Managed after adoption | The tool must first stop its management of the objects. Its adaptor or an administrator confirms the handover. |

Direct writes to an object that another tool manages are blocked. On its next run, that tool can overwrite such writes. The result looks like drift, and each tool then reverses the changes of the other. A tool with no marker on the device cannot be detected. Thus the policy can declare its folders, name patterns or labels as externally owned.

## Expected results

| Estate | Expected result |
|---|---|
| Manually built `/Common` with more than one naming style | Each object is bound, ambiguous or without a match. Adoption makes no configuration change. |
| One partition for each tenant, with nested folders | Names are rendered and recognised without a special case. |
| AS3 tenant together with manually built objects | Only the deployer of the tenant changes the tenant. You can adopt the other objects. |
| Two environments on one device | Names that collide are rejected before a write, and the report names the two applications. |
| New naming policy on an active estate | There are no replacements. The differences are listed. |
| Two GTM servers with identical names of virtual servers, and A and AAAA wide IPs | Each object has its own key. |
| One pool member added to an adopted pool | There is one update. The name, description, monitors and unmodelled fields do not change. |
| Two deployments claim a table and a key in that table | The grants overlap, so they are rejected in either order. Two approved keys at the same level can exist together. |
| One virtual server on two peers that are not synchronised | There are two placements, two baselines and one traffic barrier. Failover alone causes no rename. |
| iRule that computes a pool name | Retirement of matching pools is blocked until you declare the possible names. |
