# Application schema

**Proposed design** · [Workspace](workspace.md) · [Policies, iRules and data](policy-content.md) · [Shared catalogue and wrappers](shared-catalogue.md) · [Naming and ownership](naming.md) · [Planning rules](planning.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

An application is a set of components, the references between them and the places they run. A component can come from any BIG-IP module: LTM, GTM, APM, AFM, Advanced WAF or one added later. The core schema has no knowledge of individual modules. **Module packs** describe the kinds each module provides. The packs supplied with this project use the same interface as a customer's own.

| Layer | Written by | Contains |
|---|---|---|
| Application | Application, security and network teams | Components, references, dimensions, labels and constraints |
| Resource graph | Planner, or a host that supplies it directly | One or more typed resources per instance, each with its native key, desired value, dependencies and control points |
| Operations | Module pack and driver | Checked writes, policy apply, verification and their inverses |

## Application document

This example uses five modules across several sites. Its LTM pack has a registered [customer split mechanism](#how-a-split-becomes-device-changes). Field names are proposed.

```yaml
version: 1
application: checkout
owner: payments
labels: {data_class: pci}
packs: {ltm: 1, gtm: 1, apm: 1, afm: 1, awaf: 1}
dimensions:
  site: {from: placement}
  cohort: {values: [blue, green]}
imports:
  perimeter: {application: network/shared-firewall, component: internet-edge}
components:
  public-name:
    kind: gtm/wideip/a
    role: dns
    spec: {fqdn: checkout.example.net}
    uses: {pools: answers}
  answers:
    kind: gtm/pool/a
    role: dns
    uses: {members: entry}
  entry:
    kind: ltm/virtual
    role: edge
    for_each: [site]
    spec:
      destination: {allocate: public-vip, port: 443}
    uses:
      default-pool: backend
      profiles: [client-tls, http]
      apm.access: login
      awaf.policy: protection
      afm.enforced: perimeter
  backend:
    kind: ltm/pool
    role: edge
    for_each: [site, cohort]
    spec:
      members:
        select: {app: checkout, site: {dimension: site}, cohort: {dimension: cohort}}
        port: 8443
  client-tls:
    kind: ltm/profile/client-ssl
    role: edge
    for_each: [site]
    spec:
      certificate: {secret: checkout-tls}
  http:
    kind: ltm/profile/http
    management: borrowed
    name: /Common/http
  login:
    kind: apm/profile/access
    role: edge
    for_each: [site]
    uses: {policy: login-policy}
  login-policy:
    kind: apm/policy/access-policy
    role: edge
    for_each: [site]
    document: {artifact: "sha256:<digest>", format: apm-export}
  protection:
    kind: asm/policy
    role: edge
    for_each: [site]
    document: {artifact: "sha256:<digest>", format: awaf-json}
    spec: {enforcement: transparent}
release:
  controls:
    traffic:
      at: entry.default-pool
      over: cohort
      type: weighted
      mechanism: checkout-split@1
      initial: {blue: 10000, green: 0}
    waf-mode: {at: protection.enforcement, type: mode}
  stages:
    - {traffic: {blue: 9500, green: 500}, where: {site: east}}
    - {traffic: {blue: 0, green: 10000}}
    - {waf-mode: blocking}
```

For one listener on a single HA pair, remove `public-name` and `answers`, bind `site` to the pair's site and scope the first stage to that site. No module, tier or DNS name is mandatory. In a release stage, `where` limits the change to chosen dimension values. Without it, the stage covers every instance.

| Component field | Meaning |
|---|---|
| `kind` | A registered kind. Native kinds use the tmsh path, such as `ltm/virtual`, `gtm/wideip/aaaa`, `security/firewall/policy` or `asm/policy`. Packs use product names. |
| `role` | Where it runs, resolved through the [role catalogue](planning.md#configuration-axes). A borrowed component without a role resolves on each consumer's own authority. |
| `for_each` | Dimensions over which the component repeats |
| `spec` | Desired fields, validated against the kind's schema. With a `document`, these fields override it. |
| `document` | A whole policy or file supplied as [content](#content-forms) |
| `uses` | References to other components, grouped by slot, with optional [link settings](#links-with-settings) |
| `published-name` | The outside system that uses this component's [BIG-IP name](naming.md#published-names) |
| `name` | An explicit native path. Otherwise the [naming policy](naming.md#naming-policy) or an existing name binding supplies it. |
| `management` | [Management mode](planning.md#configuration-axes), `managed` by default |
| `covers` | `object` by default. `listed` limits the component to the [fields and entries it lists](#fields-left-out). |
| `labels`, `requires`, `constraints` | Selection keys, capabilities beyond those implied by the kind, and placement limits |

A document can also be [built in code](shared-catalogue.md#making-changes) with typed classes in each wrapper language. The result is the same document, with the same validation and digest.

### References and slots

A kind declares named slots. Each slot states the **traits** it accepts, its cardinality, whether order matters, and whether a reference may cross authorities. `ltm/virtual.default-pool` accepts anything with the `backend` trait. A new kind that declares the trait can fill the slot with no change to the LTM pack.

A pack can contribute slots to another pack's kind, prefixed with the contributing pack's name. The LTM pack therefore needs no knowledge of APM, AFM or Advanced WAF. Two packs cannot contribute the same slot.

Some references need an object between the two ends. The pack declares this as a **bridge**. A GTM pool member that refers to a virtual needs an entry under the GTM server for that device. A WAF policy on a virtual needs an LTM policy rule and the web security profile. The plan shows every bridge object and whether it is created, adopted or borrowed. If the application already defines an LTM policy for that virtual, the pack adds its rule or rejects the combination. It never replaces the existing policy.

### Dimensions

A dimension is a named set such as site, cohort, peer, region or customer. Its values come from placement, inventory labels or a literal list. Users can define their own. A component creates one instance per combination of its `for_each` values.

References **align on shared dimensions and collect over the rest**. In the example, `entry` at the east site refers to the two `backend` instances at east, one for each cohort. `answers` has no dimensions, so it collects `entry` from every site. If the collected set exceeds the slot's cardinality, a release control must select a value or supply a mechanism that implements the split while respecting native cardinality. Otherwise validation fails and names the component, slot and dimension. If only the consumer has a dimension, all of its instances share the one target, which must be available to each consumer's authority.

### Shapes

A pack describes the contents of a kind with nine shapes. The core validates, compares, renders and traces references through these shapes. It has no rules for any particular policy language.

| Shape | Describes | Examples |
|---|---|---|
| Scalar | One [typed value](native-types.md#where-the-types-come-from) with its units and any keywords | Address, port, duration, rate |
| Record | Named fields | Profile settings |
| List | Ordered values | iRules on a virtual |
| Map | Entries with a stable key. Order is absent, positional or taken from a field. | Pool members, policy rules, access policy items |
| Choice | Exactly one of several named records | LTM policy action, PEM rule action, access policy agent |
| Reference | Another component, an entry in the same map, or a name outside the estate | Pool, next access policy item, RADIUS server |
| Code | Source text with a language and its references | iRule, PEM Tcl filter, access policy branch expression |
| Table | Typed keys and values, inline or from a file | Data group, address list |
| Document | A content-addressed file with its own schema | WAF policy, access policy export, iRules LX workspace |

Shapes nest. A graph needs no shape of its own, because it is a map whose entries refer to each other. In YAML, a `type` with no `shape` is a scalar. A choice is a map with one key, such as `{forward: {pool: {ref: backend}}}`. A positional map is a list whose entries each have an `id`. A reference inside `spec` is written `{ref: component}`.

Compare maps and tables by key, so a moved rule or one changed record appears as that change alone. [Policies, iRules and data](policy-content.md) shows how real policies fit.

### Links with settings

Many links carry their own configuration. A slot declares the settings it accepts. `pools: answers` is short for `pools: [{to: answers}]`.

```yaml
uses:
  pools:
    - {to: answers-eu, ratio: 3, order: 0}
    - {to: answers-us, ratio: 1, order: 1}
  profiles:
    - {to: client-tls, context: clientside}
    - {to: http, context: all}
```

A setting belongs to the link. Changing a ratio changes neither end. A weighted release control can take over a setting such as `ratio` for the length of a release.

### Parts

A component can own **parts**, such as the rules of a policy or the items and agents of an access policy. Authors write parts as map entries. The pack decides how they are stored. An LTM policy rule lives inside its policy. An access policy item and its agent are separate BIG-IP objects.

- Each part has a logical ID below its component, such as `payments/checkout/login-policy/items/directory`. Renaming a map key creates a new part.
- Parts are named, adopted, changed, applied, rolled back and retired with their component.
- Other components cannot refer to a part unless the component exports it.
- Diagnostics, differences and impact reports name the part.

### Content forms

Policies can be supplied in three forms. One component uses one form at a time.

| Form | Written as | Suits |
|---|---|---|
| Existing | `management: borrowed` with a `name`, or an import | Policies owned by another team or tool |
| Document | `document`, with optional overrides in `spec` | Vendor formats, exports and very large policies |
| Structured | `spec` alone | Policies that applications change, review or release in parts |

An existing policy or document can be converted to structured form. Render the result and compare it with the original after normalisation. Accept the conversion only if they match. Otherwise list the content that the pack doesn't understand and keep the original form. Never drop it.

### Values

| Value | Treatment |
|---|---|
| Literal | Checked and normalised by the kind's schema |
| `{parameter: name}` | Resolved through the [scope chain](planning.md#rules-and-planner-extensions), recorded with its source |
| `{dimension: name}` | The current instance's dimension value. An unbound dimension in a concrete instance is an error. Resolve these values before evaluating inventory selectors. |
| `{select: labels}` | Resolved from inventory. Pinned in the plan with the selection evidence |
| `{allocate: pool}` | Proposed during planning and [reserved during execution](api/intent.md#allocations-outside-the-journal). Kept across later plans |
| `{artifact: digest, format}` | Content-addressed document, such as an iRule, WAF policy or exported access policy. The pack validates it and extracts its references. |
| `{code: text, language}` | Short inline source, such as a branch expression. Longer source is an artefact with a `language`. |
| `{ref: component}` | A link from inside `spec`. It follows the same rules as a reference in `uses`. |
| `{secret: name}` | Pin a [version proof](api/operations.md#secrets-and-sessions). Resolve the material only at the authorised worker. Compare by version or fingerprint, never by value |

### Field classes

Every field in a kind schema has a class. An application can make a field stricter or hand it back to operators. It cannot claim a field the adapter cannot write and compare.

| Class | Behaviour |
|---|---|
| Managed | Written, verified and reported as drift |
| Operational | May be changed by operators or automation, such as a pool member taken out of service. Differences are reported and preserved. A release can take temporary control through an explicit control point. |
| Device | Changed by the appliance, such as learned WAF suggestions or discovered GTM virtuals. Excluded from comparison unless the application claims it. |
| Write-only | Secrets and keys. Verified by fingerprint or version |
| Unmodelled | Present on the device and unknown to the pack. Preserved on update and listed in preview. Replacement is blocked if it would lose them. |

A `native` map can set fields that the adapter qualifies but the schema has yet to name. Unknown fields are rejected. They are never passed through silently.

### Fields left out

| In the document | Effect |
|---|---|
| Field left out | Not managed. An existing value stays as it is. A new object gets BIG-IP's default. |
| Field set to `null` | Cleared, if BIG-IP allows it to be empty |
| Map entry left out | Removed, because a map is the complete set. With `covers: listed`, it is left alone. |
| Map entry set to `null` | Removed |

Use `covers: listed` to change part of an object that the application does not own as a whole. The application needs [approved claims](naming.md#shared-writes) for those fields and entries. `covers` limits the requested change and never grants permission.

```yaml
components:
  blue-members:
    kind: ltm/pool
    name: /Common/blue
    covers: listed
    spec:
      members:
        web1: {ratio: 5}
        web2: null
```

### Composite kinds

Organisations rarely want every team to assemble virtuals and policies by hand. A composite kind expands into other components. It can be a declarative template or a [planner extension](planning.md#writing-an-extension).

```yaml
kind: acme/internet-service
parameters:
  port: {type: integer, default: 443}
  login: {type: boolean, default: false}
components:
  entry:
    kind: ltm/virtual
    role: edge
    for_each: [site]
    spec: {destination: {allocate: public-vip, port: {parameter: port}}}
    uses: {apm.access: access}
  access:
    kind: apm/profile/access
    role: edge
    for_each: [site]
    when: login
```

A component whose `when` condition is false is left out. References to it are dropped if the slot is optional. Otherwise validation fails. A condition that reads only parameters is resolved during expansion. A condition that reads `target` is resolved for each candidate placement, and the result is validated again. A target remains eligible only if an allowed alternative is valid there. Expansion is deterministic and has a depth and size limit. The plan shows the expanded components and the composite version that produced them. Logical IDs include the composite's component name, so an upgraded composite keeps the identity of unchanged parts. The core supplies a few examples and gives them no special treatment. A composite can also offer [several implementations](policy-content.md#house-abstractions) of the same intent.

### Sharing between teams

An application lists the components it shares under `exports`. Another imports one by application and component ID, as with `perimeter` above. The consumer can attach the resource and depend on its readiness. It cannot change it. The exporting team sees its consumers before a change or retirement. This lets a security team own WAF and firewall policies, an identity team own access profiles, and an application team own its listener and pools.

## Module packs

A pack is a versioned bundle with a portable description and, where needed, planning code. The worker has a matching adapter. Most of a pack is data.

| A pack declares | Purpose |
|---|---|
| Kinds and field schemas | Names, descriptions, types, units, defaults, field classes, limits and supported versions |
| Shapes and parts | The structure of each kind, which entries are parts, and how parts are stored |
| Views | How the kind maps to the [common views](#common-views) |
| Keys and namespaces | Native path, parent kind, name rules, and which kinds share a namespace |
| Traits, slots and bridges | What can refer to what, and the objects between them |
| Normalisation | Canonical form of every comparable field. Required for both desired and observed values. |
| Reverse names | What a link is called from the other end, such as a pool's `virtuals` |
| Reference extraction | Links held in text or documents, including iRules, LTM policies and access policies |
| Implicit objects | Objects the device creates as a side effect, such as nodes and virtual addresses |
| Session effect | Whether a change affects existing sessions, only new ones, or needs them to end |
| Policy apply | The operation that makes a stored change take effect, and how to verify the active version |
| Controls | Fields a release can ramp, select or move through modes, with versioned mechanisms and their requirements |
| Sync domain | Which replication group carries the kind |
| Requirements | Module provisioning, licence, device version and driver capabilities |
| Inverse and retirement rules | How to restore, what cannot be restored, and when removal is safe |

A **generic catalogue pack** gives every kind in the REST route catalogue an identity and an observe-only mode. Discovery, references and borrowing therefore work before a module has a dedicated pack. Writing requires an adapter qualified for that kind and device version.

### Common views

A trait can carry a read-only view. The pack maps its kind to the view, so tools can work across modules without knowing each one.

| View | Contains | Provided by |
|---|---|---|
| `rule-set` | Ordered rules with their conditions, actions, references and state | LTM, AFM and PEM policies, access policy branches |
| `table` | Key and value types, records, source and version | Data groups, address and port lists |
| `code` | Language, source digest, references and requirements | iRules, PEM filters, branch expressions |
| `listener`, `backend`, `name` | Address and port, members and health, published name and targets | Virtuals, pools, wide IPs and their equivalents |

Views support questions such as “which rules send traffic to this pool?” and “what changed in this policy?” They don't translate a rule from one module to another, because the meanings differ. To express one intent in several ways, use a [composite kind](#composite-kinds).

### How the main modules fit

| Module | Typical kinds | Attached through | Takes effect | Release controls |
|---|---|---|---|---|
| LTM | `ltm/virtual`, `ltm/pool`, `ltm/rule`, `ltm/profile/*`, `ltm/policy` | Virtual fields | On commit. A draft LTM policy must be published. | Weights, pool selection, member and virtual availability |
| GTM | `gtm/wideip/*`, `gtm/pool/*`, `gtm/server` and its virtuals | Wide IP to pool to server virtual to listener | On commit and propagation through the GTM sync group. Cached answers last for their TTL. | Pool and member ratios, availability |
| APM | `apm/profile/access`, `apm/policy/access-policy`, `apm/aaa/*`, `apm/sso/*`, `apm/resource/*` | Access profile and per-request policy on the virtual | After the access policy is applied. Existing sessions need an explicit policy. | Profile selection. Split traffic at the listener or pool. |
| AFM | `security/firewall/policy`, rule, address and port lists, `security/nat/policy` | Staged and enforced fields on a virtual, self IP or route domain, or global rules | After rule compilation, which a device can defer | Absent, staged, enforced |
| Advanced WAF | `asm/policy` and its referenced sets | LTM policy rule and web security profile on the virtual | After the policy is applied | Transparent, blocking, and policy selection |
| PEM | `pem/policy`, `pem/listener`, `pem/profile/spm`, forwarding and service chain endpoints | Enforcement profile on a virtual. Policies are global, set per subscriber, or chosen at run time by a policy server. | On commit. The pack states the effect on existing subscriber sessions. | Policy selection, rule order and rate limits |
| Platform | `net/*`, `sys/file/*`, `sys/provision` | Prerequisites | Varies | None. Usually borrowed. |

iRules and data groups belong to the LTM pack and are covered in [policies, iRules and data](policy-content.md). Other modules, including SSL Orchestrator, carrier-grade NAT and bot or DoS profiles, use the same interface. A missing provisioned module makes a target ineligible. Planning an application never changes provisioning, because that can restart services.

### Policy apply

For several modules, stored configuration and active configuration differ. A successful write proves only that the change is stored. Applying an access or WAF policy, or publishing an LTM policy draft, is its own step. It runs after all related writes and before any exposure. Verify the active version.

Advanced WAF policies are also outside BIG-IP transactions. On a 21.1 device, a WAF change sent with a transaction ID took effect at once and stayed after the transaction was cancelled. Plan each WAF change as its own step with its own saved value and inverse. Never place it in a step that promises to commit or fail as a whole. Restoring the stored value needs another apply, so the inverse includes it. Group edits to the same policy so that it is applied once. In these documents, *activation* means exposing traffic, which is a separate step.

### Controls

Weighted traffic is one way to release a change. A control point has a type, a target and an ordered or weighted set of settings. The target can be a field, slot, link setting, part or table record. Put a key that contains dots in brackets, as in `hosts.records["api.example.net"]`.

| Type | Examples | Rollback |
|---|---|---|
| Weighted | Pool split, GTM ratio | Previous verified weights |
| Selection | Virtual's pool, access profile, WAF policy or iRule | Previous target, retained until the window closes |
| Mode | Firewall staged to enforced, WAF transparent to blocking | Previous mode |
| Availability | Enable, disable or drain a member, virtual or wide IP | Previous state |

A stage can set several controls. They still need an explicit order when they affect the same path. Moving to a weaker security mode reduces protection, even during rollback. The policy names who may approve it and whether an automatic rollback may do so. Without that permission, rollback restores traffic routing and holds the security mode for a decision.

#### How a split becomes device changes

A control names the logical decision a release wants to change. A **mechanism** is the versioned pack implementation of that decision. An application can request an allowed mechanism or let estate policy choose one deterministically. Record the choice for each placement. A single pool reference supports selection by itself. A weighted control on that slot needs a mechanism that can actually distribute traffic across the collected backends.

For example, `checkout-split@1` is a proposed customer pack mechanism. It keeps blue as the virtual's single default pool during rollout. It attaches a reviewed iRule with explicit bindings to both pools and a data group record giving green's share of new eligible connections in basis points. The implementation must account for persistence, rule priority, earlier policy decisions and any traffic that bypasses it. Both pools remain dependencies while referenced, even at zero weight.

| Phase | Expected preview for the east site on each independent T1 peer |
|---|---|
| Prepare | Resolve distinct blue and green member sets in east. Show both pool paths, rule digest, attachment order, table key, owners and baseline per peer. Create or qualify the resources with green at zero. |
| Attach | Treat attachment as possible exposure. Verify the starting path and the effective rule on both peers. A pre-existing split must match the verified starting checkpoint. |
| Ramp | Change the record from 0 to 500. The requested and effective allocations are 9,500 blue and 500 green. West stays unchanged. Check each peer and measure the serving path separately. |
| Recover | On failure, stop promotion, inspect uncertain submissions and restore each changed peer's prior verified record. Check routing and drain green before removing dependencies. Restore the prior attachment if rolling back the preparation too. |

The initial setting describes the required starting allocation. It never authorises resetting an existing distribution. A resumed run starts at its saved checkpoint. A move to 100% green still needs a separate verified cutover to remove any fallback or code reference to blue before retirement.

A pack must declare the selection unit, eligible population, granularity, allowable transitions, dependencies, exposure points, readback, convergence, drain and inverse for its mechanism. The [planner](planning.md#compiling-a-plan) rejects an unavailable mechanism, indistinguishable destinations or an unsafe intermediate state. It never silently substitutes a hard switch for a ramp.

### Sync domains

One device can belong to several replication groups. LTM folders follow their device group. GTM configuration follows the GTM sync group, which can include different devices. WAF policy replication is enabled separately on a device group. The pack states the domain for each kind, and inventory supplies the members. A configuration authority is therefore one sync domain on one set of devices. It is not a module or a whole appliance.

## Following BIG-IP as it changes

The core has no list of modules, kinds, profiles, protocols or policy actions. All of these are data in versioned packs, so most changes need a pack update and none of the planner's code.

| What changes | How it is handled |
|---|---|
| New field on a known kind | Read, preserved and listed as unmodelled straight away. A minor pack release can describe it. Management requires [operation-specific evidence](shared-catalogue.md#coverage-by-operation). |
| New profile or monitor type | Recognised through its [family](#kind-families). Can be borrowed and attached at once, and managed after that kind is qualified. |
| New protocol | Protocols are open names. A listener is valid if the target advertises the protocol and the profiles it needs. |
| New policy condition, action or agent | A new alternative in a choice. When read, an unknown alternative is kept exactly as found. It cannot be written until the pack supports it. |
| New module or policy language | A new pack. It can start with documents and add structured form later. |
| Changed default | The plan records the effective value and the version it came from. A difference between versions is reported. |
| Removed or replaced feature | The pack gives the last supported version and any replacement. Affected components are reported before an upgrade. |

Readers are tolerant and writers are strict. An unknown value never makes an object unreadable, and is never dropped, guessed or converted to a known value.

### Kind families

Many kinds differ only in their fields. A pack can describe a family once and generate its members from the catalogue. Of the 61 LTM profile pages in the current catalogue, 58 share the same parent setting, `defaultsFrom`. So do all 71 LTM and GTM monitor pages.

```yaml
family: ltm/profile/*
trait: profile
shared-fields:
  defaults-from: {shape: reference, to: same-kind}
  description: {shape: scalar, type: string}
members: {from: catalogue}
```

A family supplies identity, naming, inheritance, attachment and comparison. Compare the fields set on the object and also the effective values inherited from its parent, because a change to a parent profile changes every child.

### Versions and mixed estates

Each kind, field and choice records the BIG-IP versions and modules that support it. Validate a component separately for each target, since one application can run on several versions. If a target lacks a required feature, it is ineligible. A component or field can instead use a `when` condition. Prefer conditions on capabilities, such as `target.has('http3')`, to version numbers.

Before a software upgrade, compare every managed and adopted resource with the pack for the new version. Report removed kinds, changed defaults, fields that will need a decision and stored rollback values that the new version might reject. After the upgrade, observe everything again and qualify each operation before writing. Evidence from the old version doesn't carry over.

### Extending an existing pack

Another pack can extend a kind it doesn't own. It can add fields, choice alternatives, slots and controls, all prefixed with its name. It cannot change the meaning of anything already defined. A site can therefore support a hotfix, a new feature or an in-house convention without forking the supplied pack. If the original pack later adds the same field, a migration moves the prefixed one across.

### Version rules

- The document, the pack interface and each pack have separate versions. An application names the major version of each pack it uses.
- A minor pack release can add fields, alternatives and kinds. Removing one, or changing its meaning, default or identity, needs a major release.
- A major release supplies a migration that rewrites the document offline and reports anything it cannot convert. Nothing is migrated during planning or execution.
- A plan pins exact pack versions. Updating a pack affects new plans only.
- New shapes are rare and change the pack interface version. Add one only if several modules need it.

Pack data is the reviewed layer of the [shared catalogue](shared-catalogue.md#sources), which also generates the wrappers and manuals. Generate a first draft of each pack from the route and field catalogues for that BIG-IP version, then review the differences from the previous version. The catalogues give names, types, defaults and access flags. References, choices, normalisation and policy apply still need an author and tests. The current inputs cover REST v21 and tmsh v17, so each supported version needs its own inventory.

## Validation

Validation runs at three points in [plan compilation](planning.md#compiling-a-plan). Each pass returns its remaining checks with the source paths that introduced them.

1. **Before placement**, pin pack and composite versions, resolve imports and expand parameter-only branches and literal dimensions. Check schemas, choices, parts, declared references, slot traits and control types. Reject unknown names and expansion cycles. Keep placement dimensions, target conditions and unresolved cardinalities as explicit constraints.
2. **For each candidate**, bind its dimension values, evaluate target conditions, choose composite implementations and resolve selectors. Validate concrete values, reference alignment, authority scope, order and cardinality. Include bridges, implicit objects and control mechanisms in capacity and capability checks.
3. **On the complete assignment**, check cross-target references and every control's start, intermediate settings and rollback path. After naming, check the exact native actions, permissions and inverses. No deferred check may survive into an executable plan.

Return all diagnostics together with the source path, component, instance and rule. Generate a JSON Schema for the document and for each pack from the shared catalogue, so editors and pipelines can validate without running the planner.

## Starting point

Current managed reads cover virtuals, pools, iRules and TCP monitors. Archive reads also cover GTM pools and wide IPs. WAF and firewall objects can only be borrowed. The pinned v21 REST catalogue lists LTM, GTM, APM and firewall resources. Its few `/mgmt/tm/asm` routes exclude policies. A 21.1 lab device does serve them there. The catalogue needs those routes added, and the Advanced WAF adapter must qualify them. Each module needs its own read, write, policy apply and inverse tests before a live write.
