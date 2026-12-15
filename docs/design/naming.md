# Naming, ownership and adoption

**Proposed design** · [Workspace](workspace.md) · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Object model](object-model.md) · [Shared catalogue and wrappers](shared-catalogue.md) · [Planning rules](planning.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

Users keep their names. The planner tracks each resource by a logical ID and treats its BIG-IP name as data. An estate with inconsistent names, several deployment tools and years of history can be brought under management without renaming anything.

## Identity

| Identity | Example | Rules |
|---|---|---|
| Logical ID | `payments/checkout/backend{cohort=green,site=east}` | Built from owner, application, component and dimension values. Stable for the life of the resource. Never parsed from a native name. |
| Placement | `payments/checkout/entry{site=east}` on `east-t1-a` | Identifies a logical instance on one configuration authority. The deployment key scopes the logical ID. |
| Native key | `{authority, kind, name, parent}` | Identifies one writable object. Used for conflict checks, claims and fences. It is an [object reference](object-model.md#identifiers) and the authority it is on. |
| Labels | `{tier: gold, site: east}` | Free-form keys for selection and naming. Never an identity and never, on their own, a permission. |

A logical resource can have several placements. A **name binding** associates one placement with one native key at a given revision. Keep its name source, rule, ownership evidence and prior revisions needed for rollback. Two independently configured T1 peers have separate authorities, bindings and baselines even at an identical path. A synchronised group has one binding with a designated writer and convergence evidence per required member. Changing the active peer alone never renames anything.

Keep one native resource record per canonical key across deployments. Any number of placements may reference it. A managed object has one designated lifecycle owner. [Ownership claims](#shared-writes) describe who may change its contents.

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
- A child object includes its parent. Two GTM servers can each list a virtual called `/Common/checkout`.
- The name is always full. Most names are paths that hold the partition and any folders. Some are [bare, and settings have none](object-model.md#what-an-object-is). The partition is never stored as a second field.
- Names are scoped by folder within an authority. Route domains scope addresses. They don't separate names, so two virtuals in one folder need different names even in different route domains. See [names, folders and partitions](object-model.md#names-folders-and-partitions).
- An environment isn't part of the native key. Lab and UAT on one device need different folders or names. Two independent declarations of the same native key conflict. Report both logical IDs. Allow explicit references and approved contributions to the same shared object. A matching name alone never establishes sharing.
- The pack declares which kinds share a namespace, plus the length and character rules for that device version. Names are case-sensitive. Normalise the spelling of paths and addresses, and nothing else.

## Naming policy

A naming policy renders names for new resources and recognises names that already exist. It is versioned input to the plan. Names are chosen in this order:

1. The component's explicit `name`.
2. The name in the existing name binding.
3. The first naming rule that matches.
4. Otherwise validation fails. There is no built-in default convention.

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

Placeholders use the planner's [expression language](planning.md#writing-an-extension). They can read the logical ID, dimensions, labels and normalised fields. An organisation whose convention lives in an IPAM, CMDB or naming service can register a `NamingPolicy` extension instead.

- A missing value is an error. So is a name that is too long or contains an invalid character. Shorten names only through an explicit rule, such as a fixed-length prefix plus a digest.
- Rendering happens after placement, because site and device labels can affect the name. Check the results against each other, every other deployment on the authority and the observed inventory.
- Patterns use a linear-time regular expression engine. Recognition returns candidates and labels with the matching rule. Several matches stay ambiguous until a person or a more specific rule decides.
- If a rendering and a recognition rule share an ID, validation renders sample names and checks that they are recognised with the same labels.
- `temporary` names an object for part of a plan, such as while [two objects swap names](object-model.md#the-order-of-steps). It must not match an existing name. Without this rule, a plan that needs a temporary name is blocked.
- A policy can require names to match its rules, warn when they differ, or ignore the difference. It can never rename an existing object as a side effect.

### Changing names

A new policy version applies to new name bindings. Existing resources keep their names, and `explain` lists those that differ from the current rule.

A rename is a separate request, made as one change to a [draft](object-model.md#renaming). It creates the object under its new name, moves references, verifies, then retires the old one. If two objects swap names, one of them [passes through a temporary name](object-model.md#the-order-of-steps). Some kinds cannot coexist under two names, such as two virtuals with the same listener address, port and traffic scope. The plan then needs a maintenance step or is blocked.

BIG-IP can also move some kinds natively, mostly in LTM. In one step this renames the object and updates the virtuals and LTM policies that use it. It is off by default, through the `mcpd.mvenabled` setting, and is refused while an iRule names the object. Use it only where the administrator has turned it on. Never change that setting as part of a plan.

Some words cannot be used as names. tmsh rejected an LTM policy rule called `all` because it is a keyword. The pack lists reserved words for each kind, and naming checks them before planning.

iRules, LTM policies and data groups can hold names as text. Extract literal references and list them for review with the change. A managed iRule can [bind its names](policy-content.md#irules) to components, so a rename updates the rendered source. A name computed at run time, such as `pool "pool_$host"`, stays an unknown reference. It blocks the rename or retirement of every object it could match until someone declares the set of possible names with `may-use`.

### Parts

[Parts](application-schema.md#parts), such as access policy items and agents, take their names from their component. The pack supplies a pattern for each stored part, such as `{component}_act_{part}`. A naming rule can override it by matching the part's kind. Adopted parts keep their existing names, including names generated by the BIG-IP policy editor.

### Published names

Some names are an interface with a system outside BIG-IP. A policy server asks for a PEM policy by name, a login script assigns a resource, and a monitoring tool polls a virtual. Set `published-name` on the component to the system that uses it. Changing or retiring that name then needs approval from the owner of that system, even if no BIG-IP object refers to it.

## Labels

Labels can come from inventory, a CMDB, recognised names, device metadata or the application document. The policy lists its sources in order for each label key. Two sources of equal rank that disagree leave the label unresolved.

Record the source with every value. Anyone who can create an object can choose its name and description, so labels from those sources can select and group resources but cannot grant access. Permission and ownership rules accept labels only from sources marked as trusted.

### Matching devices across sources

A CMDB might list hostnames while discovery returns serial numbers. Each inventory source declares match keys, such as serial number, management address or a normalised hostname. The policy ranks sources for each field. Unmatched records, several matches and disagreements on a required field are reported and block only the affected targets. Once matched, a device keeps its stable ID through a hostname change.

## Ownership

Ownership decides which deployment can change a resource. A matching value, name or label is not ownership. Drivers report what they observe. An `OwnershipProvider` then interprets that evidence with the execution store's records.

| Provider | Suits | Limits |
|---|---|---|
| Ledger in the execution store, used by default | Every kind, including objects with no spare field. Leaves nothing on the device. | Other tools cannot see it. Back it up with the store. |
| `metadata` entry | Virtuals, virtual addresses, pools, nodes, SNATs, iRules, wide IPs, GTM pools, GTM servers and data centres | Many kinds have no `metadata`, including GTM server virtuals, TCP monitors, HTTP profiles, access profiles and firewall policies. |
| Token in `description` | Kinds without `metadata` whose descriptions are free to use | Often used for tickets or notes. Preserve all other text. |
| Partition or folder | Tenants that own everything in a folder | Coarse. Needs an exclusion list for shared objects. |
| `appService` and other tool markers | Detecting objects owned by another tool | Shows another owner. Never grants ownership. |
| CMDB or other external record | Organisations with an authoritative register | Must support a conditional claim, or be paired with the ledger. |

A policy chooses one authority for write decisions and any number of corroborating providers. Return `owned`, `unowned`, `owned by another` or `unknown`, with evidence. Disagreement is a conflict and blocks writes. An object-level marker is written in the same checked change as the object. Exclude markers from value comparison and drift.

### Shared writes

An ownership claim records the native key, owner deployment, logical ID, scope, approval, evidence and revision. It survives the run. The designated owner controls adoption, sharing, replacement, rename and deletion. It can hold an exclusive content claim or approve separate claims on parts of the object. Before any lifecycle change, check all contributors, readers and retained revisions. A contributor cannot delete the containing object.

- Express content scopes as paths of canonical field IDs and stable map or table keys, never list positions. For example, `records["api.example.net"]` is one entry. Resolve aliases first. Equal paths and ancestor/descendant paths overlap. A whole-object claim overlaps every path. Reject overlapping grants to different owners atomically across deployments.
- A [listed edit](application-schema.md#fields-left-out) requests only the paths it touches. Check explicit removals too. Replacing a complete collection requires its entire scope. Reordering entries requires ownership of the ordering field or sequence. An import or a borrowed reference confers read access only.
- Keep the grant separate from the run's temporary **write footprint**. An adapter declares the smallest unit it can conditionally update and verify, including any coupled fields. Use an entry only if independently protected. Otherwise serialise writers on the whole native key and use a fenced, lossless merge. If neither is possible, route changes through the designated owner or block them.

For a shared table, save each claimed entry's presence, value and verified after-image. Under the required footprint, re-read the object and check the claim revision, affected values and all decision prerequisites. Merge into that fresh version, fence that version at commit and verify preservation of unrelated entries. A failed fence requires fresh inspection. Never replay a stale replacement.

During rollback apply the inverse only to the run's entries that still match its verified effects. Preserve changes outside the scope. A changed claim, conflicting entry, incomplete read or inability to prove the merge is safe blocks the affected inverse and protects its dependencies. Use this rule in [recovery](reconciliation.md#step-and-rollout-semantics) even if the device requires a whole-object write.

## Adoption

Adoption brings an existing resource under management without changing its configuration.

| Step | Result |
|---|---|
| Discover | Read the chosen scope from live devices or an archive. Include the reference graph and coverage gaps. |
| Recognise | Apply naming rules, references, labels and inventory to suggest an application, component and dimension values. |
| Review | Report proposed bindings, ambiguous matches, shared objects, other owners, unmodelled fields and differences from the desired state. Accept corrections as an explicit mapping file. |
| Claim | Record ownership with the observed revision, actor and approval. This is a store transaction. An on-device marker is a separate, previewed change. |
| Manage | Start in observe-only mode if preferred. Choose the managed fields, then allow changes. |

- Discovery and review work offline and need no write access. An archive can support a review. A claim needs a live observation of the same object.
- An adopted object keeps its name, its unmanaged fields and its place in shared structures.
- Adoption proves ownership only. The first change still needs a complete before-image and a qualified inverse.
- A shared object is adopted once, by its designated owner. List every consumer first, including consumers outside the chosen scope.
- Retiring an application keeps its adopted objects by default. Deleting them needs a separate approval.
- `relinquish` ends management, removes any marker and leaves the object and its configuration in place. It is refused while a run is active or a retained rollback needs the object.
- Both owners approve a transfer. Ledger-only ownership can move in one store transaction. An external marker needs a [recoverable handover](api/intent.md#inventory-and-relationship-consistency).

## Working with other tools

Many estates already use AS3, iApps, Terraform, Ansible or scripts. The planner can coexist with them in three ways.

| Arrangement | Management mode | Effect |
|---|---|---|
| The tool keeps its objects | Borrowed or observe-only | The planner can depend on them and check readiness. It never writes to them. |
| The planner decides and the tool deploys | Delegated | Changes are sent as a [bundle](planning.md#bundles) through a registered deployer. |
| The planner takes over | Managed after adoption | The tool must first stop managing the objects. Its adapter or an administrator confirms the handover. |

Direct writes to an object that another tool manages are blocked. The tool might overwrite them on its next run, which would look like drift and cause both tools to fight. A tool with no on-device marker cannot be detected, so the policy can declare its folders, name patterns or labels as externally owned.

## Acceptance scenarios

| Estate | Expected result |
|---|---|
| Hand-built `/Common` with several naming styles | Every object is bound, ambiguous or unmatched. Adoption makes no configuration change. |
| One partition per tenant with nested folders | Names render and are recognised without a special case. |
| AS3 tenant beside hand-built objects | The tenant is changed only by its deployer. The other objects can be adopted. |
| Lab and UAT on one device | Colliding names are rejected before any write, naming both applications. |
| New naming policy on a running estate | No replacements. Differences are listed. |
| Two GTM servers with identical virtual names, and A plus AAAA wide IPs | Each object has its own key. |
| One pool member added to an adopted pool | One update. The name, description, monitors and unmodelled fields are unchanged. |
| Two deployments claim a table and a key within it | Reject the overlapping grants in either order. Two approved sibling keys can coexist. |
| One virtual on two unsynchronised peers | Two placements, two baselines and one traffic barrier. Failover alone causes no rename. |
| iRule that computes a pool name | Retirement of matching pools is blocked until the possible names are declared. |
