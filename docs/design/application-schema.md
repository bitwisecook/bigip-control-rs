# Application schema

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Workspace](workspace.md) · [Policies, iRules and data](policy-content.md) · [Shared catalogue and bindings](shared-catalogue.md) · [Naming and ownership](naming.md) · [Planning rules](planning.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

An application is a set of components, the references between them and the places where they run. A component can come from any BIG-IP module, such as LTM, GTM, APM, AFM or Advanced WAF. The core schema has no knowledge of individual modules, so you can add another module later. **Module packs** describe the kinds that each module supplies. The packs of this project use the same interface as the packs of a customer.

| Layer | Written by | Contains |
|---|---|---|
| Application | Application, security and network teams | Components, references, dimensions, labels and constraints |
| Resource graph | The planner, or a host that supplies the graph directly | One or more typed resources for each instance. Each resource has its native key, desired value, dependencies and control points. |
| Operations | The module pack and the driver | Checked writes, policy apply, verification and their inverses |

## Translate application intent to resource shapes

The application schema describes resources and the relationships between them. Module packs translate a component into [kinds](../glossary.rst#term-Kind) and values. The estate planner uses that graph with inventory and placement rules. Execution receives only a checked plan.

<a id="application-schema-flow-diagram"></a>

<!-- diagram: linked plan-flow -->

![Desired resources enter the estate planner. Qualify the preview before admitting checked execution.](../guides/plan-flow.svg)

[Plan a two-site release](../../bindings/python/docs/reference/application/plan.md) · [Define a module pack](application-schema.md#module-packs) · [Diagram source](../guides/plan-flow.dot)

<a id="application-schema-worked-example"></a>

Run the fixture with the Python binding installed. Inspect the east canary and the allocations for both sites in the promotion stage.

```bash
python bindings/python/examples/estate/estate.py release fixtures/estate/checkout-two-site-release.json
```

Follow [checkout from application input to deployed objects](checkout-workload.md#application-input). The worked example gives the exact native component fields, their placement and keys, the deployment sequence, and the ownership boundary of each supported workload form.

## Application document

For pools backed by an external service, see [external workload backends](external-backends.md).

Start with the [native checkout YAML](diagrams/checkout-workload.yaml).
The [native parser](../../crates/application/src/native.rs) accepts YAML or
JSON with `version`, `application`, `owner` and `components`. Add `packs`
for composite kinds and `dimensions` for repeated components. Compile the
parsed document with a role binding to its authority. Follow the [checkout
preview and deployment walkthrough](checkout-workload.md#preview-and-prepare)
to see where a draft enters checked execution.

The following design sketch shows five modules at more than one site. Its
LTM pack has a registered [customer split mechanism](#how-a-split-becomes-device-changes).
Use the checkout YAML above as executable input. The current native parser
rejects top-level `labels`, `imports` and `release` from this sketch.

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

The design does not require a separate tier or DNS name. To adapt the
sketch for one listener on a single HA pair, change the following items.

1. Remove `public-name` and `answers`.
2. Bind `site` to the site of the pair.
3. Limit the first stage to that site.

In a release stage, `where` limits the change to the selected dimension values. Without `where`, the stage includes all instances.

| Component field | Meaning |
|---|---|
| `kind` | A registered kind. Native kinds use the tmsh path, such as `ltm/virtual`, `gtm/wideip/aaaa`, `security/firewall/policy` or `asm/policy`. Packs use product names. |
| `role` | The place where the component runs. The [role catalogue](planning.md#configuration-axes) resolves the role. A borrowed component without a role resolves on the authority of each consumer. |
| `for_each` | The dimensions over which the component repeats |
| `spec` | The desired fields. The schema of the kind validates them. If there is a `document`, these fields override it. |
| `document` | A full policy or file, supplied as [content](#content-forms) |
| `uses` | References to other components. Slots group the references, and each reference can have [link settings](#links-with-settings). |
| `published-name` | The external system that uses the [BIG-IP name](naming.md#published-names) of this component |
| `name` | An explicit native path. Without it, the [naming policy](naming.md#naming-policy) or an existing name binding supplies the name. |
| `management` | The [management mode](planning.md#configuration-axes). The default is `managed`. |
| `covers` | The default is `object`. `listed` limits the component to the [fields and entries that it lists](#fields-left-out). |
| `labels`, `requires`, `constraints` | Selection keys, capabilities other than those that the kind implies, and placement limits |

Use the [native component definition](../../crates/application/src/native.rs)
for the fields accepted by the current parser. The table also includes
fields from the wider design. See [typed forms in the language bindings](shared-catalogue.md#how-to-make-changes).

### References and slots

A kind declares named slots. Each slot states these properties:

- the **traits** that it accepts
- its cardinality
- if the order is important
- if a reference can cross authorities

`ltm/virtual.default-pool` accepts each kind that has the `backend` trait. A new kind that declares the trait can fill the slot, and the LTM pack does not change.

A pack can add slots to a kind of a different pack. The name of the slot starts with the name of the pack that adds it. Thus the LTM pack has no knowledge of APM, AFM or Advanced WAF. Two packs cannot add the same slot.

Some references must have an object between the two ends. The pack declares this object as a **bridge**. These are examples:

- A GTM pool member that refers to a virtual server must have an entry below the GTM server for that device.
- A WAF policy on a virtual server must have an LTM policy rule and the web security profile.

The plan shows each bridge object. It also shows if the object is created, adopted or borrowed. If the application already defines an LTM policy for that virtual server, the pack adds its rule or rejects the combination. The pack never replaces the existing policy.

### Dimensions

A dimension is a named set, such as site, cohort, peer, region or customer. Its values come from placement, inventory labels or a literal list. Users can define their own dimensions. A component creates one instance for each combination of its `for_each` values.

References **align on shared dimensions and collect over the other dimensions**. In the example, `entry` at the east site refers to the two `backend` instances at east, one for each cohort. `answers` has no dimensions, so it collects `entry` from all sites.

If the collected set is larger than the cardinality of the slot, a release control must do one of these:

- Select a value.
- Supply a mechanism that implements the split and obeys the native cardinality.

Otherwise, validation fails and names the component, the slot and the dimension.

If only the consumer has a dimension, all of its instances share the one target. That target must be available to the authority of each consumer.

#### Literal dimensions in a concrete workload

The single-authority compiler in Rust, Ansible and Terraform expands literal
`values` in version 1 workload documents. A repeated component supplies a
native path with a `{dimension-name}` placeholder for each dimension needed to
make the path unique. The compiler rejects duplicate resulting keys. In a
scalar field, `{dimension: name}` supplies the bound value for catalogue
validation.

```yaml
version: 1
application: checkout
owner: payments
dimensions:
  cohort: {values: [blue, green]}
components:
  backend:
    kind: ltm/pool
    role: edge
    for_each: [cohort]
    name: /Common/checkout-{cohort}
    spec:
      description: {dimension: cohort}
```

With `edge` bound to this authority, this produces two managed pools. A
reference to `backend` from a component that also repeats on `cohort` selects
its own cohort. A reference from a component without `cohort` collects both
pools in the listed order and requires a slot that accepts both. Each instance
retains a logical identifier such as `backend{cohort=blue}`, independent of its
native path. Dimension names and values use ASCII letters and digits, underscores,
dots and hyphens. A document can expand to at most 10,000 component instances.

#### Inventory dimensions in a concrete workload

A dimension can take its values from an inventory label of the selected units.
`label` names the inventory label, and the default is the name of the dimension.

```yaml
dimensions:
  site: {from: placement}
  region: {from: inventory}
  tier: {from: inventory, label: service-tier}
```

`compile_for_placement` binds all the derived dimensions of a component to one
selected unit. A component that repeats on `site` and `region` thus has one
instance for each unit, and not each combination. The compiler refuses a
missing label, a label that is not an identifier, and two units of the role
that the dimensions of the component cannot tell apart.

#### Placing a concrete workload across an estate

Bind each component role to an authority. Rust's `compile_estate` compiles
one checked workload per authority. A stage selects and orders its authorities
from those plans. Rust, C, Go and Python expose this through the estate transaction.
Ansible uses the coordinator through its `workload_stage` module. Terraform's
`bigipcontrol_workload_stage_preview` data source supplies the approval digest to
`bigipcontrol_workload_stage`. Apply requires the reviewed participant previews
to match before any participant prepares.
The compiler resolves a roleless borrowed object where a local consumer uses it.
The same native key can appear on different authorities. A catalogue link with a
remote target is refused in this concrete form. A DNS pool can use a
[bridge](#bridges-in-a-concrete-workload) instead. The separate estate traffic plan
can still use an explicitly configured DNS serving path.

Rust's `compile_for_placement` accepts the estate's selected units for the same
application and a reviewed authority binding for each role and selected unit.
With `site: {from: placement}`, a component that repeats on `site` uses the
site labels of the selected units for its role. Each authority must match
the selected unit's exact membership and name one of its members as writer.
A repeated component requires a distinct, valid site label for each selected
unit. A component
that uses a role with multiple selected units must repeat on the derived site
dimension. A roleless borrowed component can still be resolved locally and
shared across sites. The compiler aligns component references by site and
refuses links whose selected instances belong to different authorities. It
compiles offline and leaves device readiness and qualification to execution.

The estate prepares the selected devices before it makes a durable commit
decision. The participant journal retains the same typed intent, owner and
creation-claim policy that a single-device workload uses. A recovered switch
uses that journal to settle the earlier attempt before switching the remaining
participants. A host can scope recovery to a single stage and bind the journal
to the compiled intent, switch order, approvals, policy and management endpoints.

#### Bridges in a concrete workload

A DNS pool can use a virtual server of another authority through the entry of a DNS server:

```yaml
answers:
  kind: gtm/pool/a
  role: dns
  name: /Common/checkout
  bridges:
    - {to: entry, through: gtm/server/virtual-servers, name: '/Common/edge-{site}'}
```

`to` is an `ltm/virtual` component. `name` is the DNS server, and `entry` is the name of its entry. The default for `entry` is the native path of the target. The names can use the dimensions of both ends. Each aligned target has one bridge, and two targets cannot share one.

`management` tells who makes the entry and the pool member:

- **`borrowed`**, the default. Both must exist. The plan requires both on the authority of the pool, and writes neither.
- **`managed`**. The stage makes each one that is absent, and claims it for the owner of the workload. It never changes one that is present.

```yaml
bridges:
  - to: entry
    through: gtm/server/virtual-servers
    name: '/Common/edge-{site}'
    management: managed
    spec: {destination: '192.0.2.10:443'}
    member: {ratio: 2}
```

`spec` has the fields of the entry, and `member` has the fields of the pool member. The default for `destination` is the address in the `spec` of the target. Give it when the target is borrowed, or when the DNS server sees another address. Two pools can use one entry if they give it the same fields.

These rules apply to a managed bridge:

- The DNS server must exist. The workload does not make a server.
- The entry goes before the pool that names it, in one transaction of the DNS authority. A new member goes after the last one, unless `member` gives `member-order`.
- If the entry is present with the same fields, the stage writes nothing and claims nothing. If a field is different, the plan has a blocker.
- A claim of another owner on the entry, or on its server, stops the stage. While the entry has a claim, another owner cannot delete or adopt the server.
- The preview lists each new entry in `entries`, with its owner and its inverse. A revert removes only what the run made, and releases those claims.
- No device has qualified these writes, so the stage stops at the capability check until a lab record exists.

If an object of the bridge is missing and the stage cannot make it, or if it cannot be read, a stage stops before any participant takes a lock. `Workload::bridges` lists each bridge with its two ends. A stage must switch the authority of the target before the authority of the pool, and `authority_order` gives such an order. A stage without the target's authority is accepted, and the author must make sure that the target serves.

A virtual server can require a WAF policy on the same device through a rule of an LTM policy:

```yaml
listener:
  kind: ltm/virtual
  role: edge
  name: /P/listener
  bridges:
    - {to: protection, through: ltm/policy/rules, name: /P/routing, entry: waf}
```

`to` is an `asm/policy` component, `name` is the LTM policy, and `entry` is its rule. The plan requires that the rule names the WAF policy, that the virtual server has the LTM policy, and that it has the profile `/Common/websecurity`. A borrowed bridge writes none of them. A REST, tmsh or archive read shows the rule.

A managed bridge makes the rule, the profile and the entry of the LTM policy in the virtual server, each one only if it is absent:

```yaml
  bridges:
    - to: protection
      through: ltm/policy/rules
      name: /P/routing
      entry: shop
      management: managed
      spec:
        ordinal: 1
        conditions: ['http-uri path starts-with values { /shop }']
```

- `spec` has the fields of the rule. The bridge gives the rule the action `asm enable policy` with the WAF policy, before the `actions` of `spec`. The rule needs its `ordinal`.
- The LTM policy must exist, or be a component of the same document. A rule of the bridge cannot also be in the `rules` of that component.
- BIG-IP publishes an LTM policy with an `asm` action only if each rule has one and one rule has no conditions. The preview refuses other rules. This is also true for `rules` of a component.
- A rule that is present with other fields is a blocker, and the stage does not change it.
- A revert removes only what the run made. BIG-IP keeps `/Common/websecurity` after a detach, so the revert removes it if the run added it. The profile `ASM_<policy>` belongs to the device: it comes and goes with the LTM policy.
- No device has qualified these writes, so the stage stops at the capability check until a lab record exists.

A pool takes its health monitors through `uses`. A list means that all of them must pass, and their order has no meaning:

```yaml
backend:
  kind: ltm/pool
  role: edge
  name: /P/backend
  uses: {monitor: [web, port]}
```

A rule of at least N monitors is refused. The document has no form for it yet.

One document describes a whole HTTPS application:

```yaml
tls:
  kind: ltm/profile/client-ssl
  role: edge
  name: /P/shop-tls
redirect:
  kind: ltm/rule
  role: edge
  name: /P/shop-rule
  spec:
    code: |
      when HTTP_REQUEST { HTTP::header insert X-Shop 1 }
listener:
  kind: ltm/virtual
  role: edge
  name: /P/shop
  spec:
    destination: 192.0.2.10:443
    ip-protocol: tcp
    snat: automap
    profiles: {/Common/http: {}}
  uses:
    default-pool: backend
    rules: redirect
    profiles: tls
```

- `profiles` names a component in `uses`, or a full name in `spec`. An SSL profile of the document goes on its own side: `clientside` or `serverside`. For an SSL profile that is not in the document, give `context`.
- BIG-IP adds a TCP profile when a new virtual server for TCP has none. It stays, and the preview lists it in `preserved`. A revert of the create also deletes that profile entry, and no create gives it back, so the revert needs `accept_irreversible`.
- `snat` is `none`, `automap` or a component of the kind `ltm/snatpool`. It has the place of `source-address-translation`, which takes no plain word. A type that is not one of these, such as `lsn`, cannot be changed.
- `vlans` in `uses` is a list of VLANs. **Without `vlans-enabled: true` in `spec`, the virtual server listens on every VLAN except these.** With `vlans-enabled: true` and no VLAN, it listens nowhere. The preview says so in `warnings`.
- A reference in `spec`, such as `defaults-from`, needs its full name: `/Common/http`, and not `http`. The preview refuses a name without a folder, because the device completes it, and then a second preview and a revert see a different value. The members of a SNAT pool can be bare addresses. They go in the partition of the pool.
- A list in `spec`, such as `rules`, takes references and full paths in one order: `rules: [/Common/_sys_https_redirect, {ref: redirect}]`. (BIG-IP refuses this iRule on a virtual server without an HTTP profile.) Then an object that the document does not make needs no borrowed component. The plan requires the object, and never writes, claims or removes it. If it is absent, the preview has the blocker `bigip.preview.absent`. This is also true for one full path in a field with one kind, such as `default-pool`, but not for a `strategy`.
- A path does not tell the kind of a monitor or of an interface in `vlans`, so those lists take only references. Add such an object as a borrowed component.
- The source of an iRule goes in `code`, or in a content artefact through `document`, and not in both. BIG-IP takes only ASCII text in an iRule, also in a comment, so the preview refuses other text and gives its line.
- Over REST, the application is one transaction. A workload cannot make an iRule over tmsh yet: tmsh takes no iRule in a transaction, so its write has no fence for the claim. The preview refuses the document before anything is sent. Use REST, or make the iRule first and declare it as `management: borrowed`.

A component lists the entries of its object as a map from the full name to the fields:

```yaml
backend:
  kind: ltm/pool
  role: edge
  name: /P/backend
  spec:
    members:
      /P/app-1:443: {address: 192.0.2.11, ratio: 3}
    unlisted: preserve
```

| Kind | Map | Name of an entry |
|---|---|---|
| `ltm/pool` | `members` | `/P/node:443` |
| `ltm/virtual` | `profiles` | `/P/profile` |
| `ltm/virtual` | `policies` | `/P/policy`. An entry has no fields. No lab record qualifies this write yet, so the preview refuses it |
| `ltm/policy` | `rules` | A name without a folder, such as `api`. No lab record qualifies this write yet, so the preview refuses it |
| `gtm/pool/*` | `members` | `/P/server:/P/virtual` |
| `gtm/server` | `devices` | A name without a folder |
| `gtm/server` | `virtual-servers` | `/P/virtual`, or a name without a folder |
| `gtm/wideip/*` | `pools` | `/P/pool` |

- Each entry has its own edit. A field that an entry does not state stays as it is, and a null entry states no fields.
- `unlisted: preserve` is the default and the only value. The preview names each entry that the plan leaves alone in `preserved`.
- A wide IP can take its pools through `uses: {pools: [first, second]}`. Then each pool is made before the wide IP, and new pools go last in the listed order. A pool that is there keeps its place. `spec.pools` can give the fields of the same pools, such as `order` or `ratio`.
- A device of a DNS server has `addresses`: one IP address or a list, such as `edge-1: {addresses: [192.0.2.1]}`. Their order has no meaning. A list replaces all addresses of the device. If one of them has a translation, the field has no known value and a write of it is refused.
- A new `gtm/server` must be in `/Common` and must have a device with an address. If not, the preview has the blocker `bigip.preview.path`.
- The server of a DNS pool member, and the pool of a wide IP, go first when the document has them.
- An entry that is in a map and in a managed bridge is refused.

A rule of an LTM policy has an `ordinal`, a list of `conditions` and a list of `actions`:

```yaml
routing:
  kind: ltm/policy
  role: edge
  name: /P/routing
  spec:
    strategy: /Common/first-match
    rules:
      api:
        ordinal: 1
        conditions:
          - {http-host: {host: true, values: [api.example.net]}}
        actions:
          - {forward: {select: true, pool: {ref: backend}}}
      rest:
        ordinal: 2
        actions:
          - http-reply redirect location https://www.example.net/
```

- An item is a map from its type to its other words, or one line in the words of tmsh. A word that stands alone has the value `true`. The catalogue must have each such word.
- A word that names an object, such as `pool`, `policy` or `datagroup`, takes a reference to a component or a full path. A component that a rule names goes first.
- Each rule needs its `ordinal`. BIG-IP takes two rules with the same one and does not say which goes first, so the preview refuses that.
- A change of a list writes the whole list, because BIG-IP names each item by its place.
- The change goes into a draft. `create-draft` of a published policy has a transaction of its own. BIG-IP also refuses a new draft with rules and its publish in one transaction, so a new policy has two steps. Traffic uses the policy only after the publish. If the publish is refused, the run removes the draft. After a lost connection, `recover` finishes the run. A delete of a policy with rules has no revert until a lab record permits to make rules. BIG-IP adds the words of `controls` and `requires` that the rules need. If a rule has an `asm` action, BIG-IP publishes the policy only when each rule has one and one rule has no conditions.

#### Status of a concrete workload

`Device::workload_status` reads what the device reports for each object and entry that the workload writes. It is a report only: it changes no plan, no run and no outcome, and a commit does not wait for it.

| State | When |
|---|---|
| `Available`, `Offline` | The device gives that word. |
| `Absent` | A complete read did not find the object. |
| `Unknown(Other)` | The device gives another word, such as `unknown` for a member that no monitor tests. |
| `Unknown(NotReported)` | No single row of the device belongs to the object. |
| `Unknown(Denied)` | The account cannot read the object or its status. |
| `Unknown(Unsupported)` | The kind has no status, or no driver of the device reads it. |

- The report gives the words of the device for the availability, the enabled state and the reason. A disabled object can be available.
- REST and tmsh give the status of `ltm/virtual`, `ltm/pool` and `ltm/pool/members`. The other kinds are unknown.
- An archive has no state of the running system. Each object that it has is `Unknown(Unsupported)`, and one that it does not have is `Absent`.
- The report leaves out a borrowed object, and an entry in `preserved`.
- Any other failure of a read, such as a lost connection, is an error.

### Shapes

A pack describes the contents of a kind with nine shapes. The core uses these shapes to validate, compare and render values, and to trace references. It has no rules for a specific policy language.

| Shape | Describes | Examples |
|---|---|---|
| Scalar | One [typed value](native-types.md#where-the-types-come-from) with its units and its keywords, if any | Address, port, duration, rate |
| Record | Named fields | Profile settings |
| List | Ordered values | iRules on a virtual server |
| Map | Entries with a stable key. There is no order, or the order comes from the position or from a field. | Pool members, policy rules, access policy items |
| Choice | Exactly one of a set of named records | LTM policy action, PEM rule action, access policy agent |
| Reference | Another component, an entry in the same map, or a name outside the estate | Pool, next access policy item, RADIUS server |
| Code | Source text with a language and its references | iRule, PEM Tcl filter, access policy branch expression |
| Table | Typed keys and values, inline or from a file | Data group, address list |
| Document | A content-addressed file with its own schema | WAF policy, access policy export, iRules LX workspace |

A shape can contain other shapes. A graph does not have a shape of its own, because it is a map whose entries refer to each other. YAML uses these forms:

- A `type` with no `shape` is a scalar.
- A choice is a map with one key, such as `{forward: {pool: {ref: backend}}}`.
- A positional map is a list in which each entry has an `id`.
- A reference in `spec` is `{ref: component}`.

Compare maps and tables by key. Then a moved rule or one changed record appears as that change alone. [Policies, iRules and data](policy-content.md) shows how the shapes describe real policies.

### Links with settings

Many links have their own configuration. A slot declares the settings that it accepts. `pools: answers` is the short form of `pools: [{to: answers}]`.

```yaml
uses:
  pools:
    - {to: answers-eu, ratio: 3, order: 0}
    - {to: answers-us, ratio: 1, order: 1}
  profiles:
    - {to: client-tls, context: clientside}
    - {to: http, context: all}
```

A setting belongs to the link. If you change a ratio, you change neither end. A weighted release control can control a setting such as `ratio` for the duration of a release.

### Parts

A component can own **parts**, such as the rules of a policy or the items and agents of an access policy. Authors write parts as map entries. The pack decides how to store them. An LTM policy stores its rules in the policy object. An access policy item and its agent are separate BIG-IP objects.

- Each part has a logical ID below its component, such as `payments/checkout/login-policy/items/directory`. If you rename a map key, you create a new part.
- Parts are named, adopted, changed, applied, rolled back and retired with their component.
- Other components cannot refer to a part unless the component exports it.
- Diagnostics, differences and impact reports name the part.

### Content forms

You can supply a policy in three forms. One component uses one form at a time.

| Form | Written as | Applicable to |
|---|---|---|
| Existing | `management: borrowed` with a `name`, or an import | Policies that another team or tool owns |
| Document | `document`, with optional overrides in `spec` | Vendor formats, exports and large policies |
| Structured | `spec` alone | Policies that applications change, review or release in parts |

You can convert an existing policy or document to structured form:

1. Convert the content and render the result.
2. Normalise the result and the original, and compare them.
3. If they match, accept the conversion.
4. If they do not match, list the content that the pack does not understand. Keep the original form, and never discard this content.

### Values

| Value | Treatment |
|---|---|
| Literal | The schema of the kind validates and normalises it. |
| `{parameter: name}` | The [scope chain](planning.md#rules-and-planner-extensions) resolves it. The plan records its source. |
| `{dimension: name}` | The dimension value of the instance. An unbound dimension in a concrete instance is an error. Resolve these values before you evaluate inventory selectors. |
| `{select: labels}` | Inventory resolves it. The plan records the exact result and the selection evidence. |
| `{allocate: pool}` | Planning proposes a value and [execution reserves it](api/intent.md#allocations-outside-the-journal). Later plans keep the value. |
| `{artifact: digest, format}` | A content-addressed document, such as an iRule, a WAF policy or an exported access policy. The pack validates it and extracts its references. |
| `{code: text, language}` | Short inline source, such as a branch expression. Longer source is an artefact with a `language`. |
| `{deferred: name}` | A value that the host knows only after another resource applies. A plan with one cannot execute. |
| `{ref: component}` | A link from a field in `spec`. It obeys the same rules as a reference in `uses`. |
| `{secret: name}` or `{source: name, secret: location}` | A [token](secrets.md#tokens). The plan records a [version proof](api/operations.md#secrets-and-sessions). Resolve the material only at the authorised worker. Compare by version or fingerprint, never by value. |

### Field classes

Each field in a kind schema has a class. An application can make a field stricter or give it back to operators. It cannot claim a field that the adaptor cannot write and compare.

| Class | Behaviour |
|---|---|
| Managed | The library writes the field, makes sure that the value is correct, and reports a difference as drift. |
| Operational | Operators or automation can change the field, for example to take a pool member out of service. The library reports a difference and keeps the value. A release can take temporary control through an explicit control point. |
| Device | The device changes the field. Examples are learned WAF suggestions and discovered GTM virtual servers. The comparison excludes the field unless the application claims it. |
| Write-only | Secrets and keys. Compare a fingerprint or a version to make sure that the value is correct. |
| Unmodelled | The field is on the device, but the pack does not know it. An update keeps it, and the preview lists it. If a replacement loses the field, the replacement is blocked. |

A `native` map can set fields that the adaptor qualifies but the schema does not name. Validation rejects unknown fields. It never lets them through silently.

### Fields left out

| In the document | Effect |
|---|---|
| Field left out | The field is not managed. An existing value does not change. A new object gets the default of BIG-IP. |
| Field set to `null` | The field is cleared, if BIG-IP lets it be empty. |
| Map entry left out | The entry is removed, because a map is the complete set. With `covers: listed`, the entry does not change. |
| Map entry set to `null` | The entry is removed. |

Use `covers: listed` to change part of an object that the application does not fully own. [Approved claims](naming.md#shared-writes) on those fields and entries are necessary. `covers` limits the requested change. It never grants permission.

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

Most organisations do not want each team to assemble virtual servers and policies manually. A composite kind expands into other components. It can be a declarative template or a [planner extension](planning.md#how-to-write-an-extension).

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

If the `when` condition of a component is false, the expansion leaves the component out. If a reference to that component is in an optional slot, the expansion also removes the reference. If the slot is mandatory, validation fails.

- The expansion resolves a condition that reads only parameters.
- The planner resolves a condition that reads `target` for each candidate placement, and validates the result again. A target stays eligible only if a permitted alternative is valid there.

Expansion is deterministic, and has a limit on depth and size. The plan shows the expanded components and the version of the composite that produced them. Logical IDs include the component name of the composite. Thus an upgraded composite keeps the identity of unchanged parts.

The core supplies a small number of examples and gives them no special treatment. A composite can also offer [more than one implementation](policy-content.md#abstractions-for-application-teams) of the same intent.

#### Composite kinds in a concrete workload

Rust reads a pack with `Pack::parse`, and `Document::expand` replaces each
composite component before the compile. The document names the exact version of
each pack in `packs`, and the component gives the parameters in `spec`:

```yaml
packs: {acme: 2}
components:
  shop:
    kind: acme/internet-service
    spec: {port: 443, login: true}
```

- A parameter is an `integer`, a `boolean`, a `string`, a `component` or a `secret`. A `component` parameter names a component of the document that uses the kind. A `secret` parameter takes a token and refuses a value.
- `{parameter: name}` gives the value of a field, and `{name}` puts it in a native name. A parameter cannot have the name of a dimension.
- `when` names a boolean parameter. A false condition leaves the component out, with its references in `uses`. A field reference in `spec` to that component is an error.
- The logical ID of the pool above is `shop.backend`. Each compiled resource has the composite kinds and the pack version that produced it.
- Composite kinds can be inside each other to a depth of eight. A kind cannot expand inside itself.

A condition on the target, and more than one implementation of a composite kind, are not in the concrete form.

#### Content and deferred inputs in a concrete workload

A document names its content by digest, and Rust supplies the text. `Artefacts::add`
gives the digest of a text, and `Artefacts::resolve` gives each component the content that it names:

```yaml
health:
  kind: ltm/rule
  role: edge
  name: /P/health
  document: {artifact: "sha256:<digest>", format: irule}
```

An internal data group takes its records in the component:

```yaml
hosts:
  kind: ltm/data-group/internal
  role: edge
  name: /P/hosts
  spec:
    type: string
    records: {api.example.net: v2, www.example.net: v1, plain.example.net: null}
```

Each record is an entry with its own edit, claim and inverse. The stage changes only the records that it lists, and a record with `null` gets no data. `unlisted: preserve` is the default and the only choice. REST writes the whole table under one fence, with the records of other writers as it read them. A record of an `ip` table needs its prefix length and the short form of its address, such as `2001:db8::7/128`, because the device keeps that form. The network of all addresses is `0.0.0.0` or `::`, without a prefix. The preview refuses another form and gives the one to use. LAB-124 qualified these writes, but not a write that removes the data of a record.

The concrete compiler has one content codec: the format `irule` for `ltm/rule` and `gtm/rule`. It refuses each other format and kind. It does not yet extract the references of an iRule, so declare them as components.

A scalar field can wait for a value from the host, such as an address from a cloud provider:

```yaml
spec:
  description: {deferred: capacity.note}
```

`Document::deferred` lists the names, and `Document::supply` gives values. The preview shows a remaining input as known after apply, and `qualify` refuses the transaction before a write. In an estate stage, one deferred input stops each participant. A link and a secret field cannot be deferred.

### How teams share components

An application lists its shared components in `exports`. Another application imports a component by application and component ID, as with `perimeter` in the example. The consumer can attach the resource and depend on its readiness. It cannot change the resource. Before a change or a retirement, the team that exports the component sees its consumers.

As a result, each team can own its components:

- A security team owns WAF and firewall policies.
- An identity team owns access profiles.
- An application team owns its listener and pools.

## Module packs

A pack is a versioned bundle with a portable description and, where necessary, planning code. The worker has a matching adaptor. Most of a pack is data.

| A pack declares | Purpose |
|---|---|
| Kinds and field schemas | Names, descriptions, types, units, defaults, field classes, limits and supported versions |
| Shapes and parts | The structure of each kind, the entries that are parts, and how the device stores parts |
| Views | How the kind maps to the [common views](#common-views) |
| Keys and namespaces | Native path, parent kind, name rules, and the kinds that share a namespace |
| Traits, slots and bridges | The permitted references, and the objects between the two ends |
| Normalisation | The canonical form of each comparable field. It is necessary for desired values and for observed values. |
| Reverse names | The name of a link from the other end, such as the `virtuals` of a pool |
| Reference extraction | Links in text or documents, such as iRules, LTM policies and access policies |
| Implicit objects | Objects that the device creates as a side effect, such as nodes and virtual addresses |
| Session effect | The effect of a change on sessions: it affects existing sessions, it affects only new sessions, or existing sessions must end |
| Policy apply | The operation that puts a stored change into effect, and how to make sure that the active version is correct |
| Controls | Fields that a release can change by weight, by selection or by mode, with versioned mechanisms and their requirements |
| Sync domain | The replication group that carries the kind |
| Requirements | Module provisioning, licence, device version and driver capabilities |
| Inverse and retirement rules | How to restore, what you cannot restore, and when removal is safe |

A **generic catalogue pack** gives each kind in the REST route catalogue an identity and an observe-only mode. Thus you can discover, refer to and borrow the objects of a module that has no dedicated pack. A write must have an adaptor that is qualified for that kind and device version.

### Common views

A trait can have a read-only view. The pack maps its kind to the view. Thus a tool can work across modules without knowledge of each module.

| View | Contains | Source |
|---|---|---|
| `rule-set` | Ordered rules with their conditions, actions, references and state | LTM, AFM and PEM policies, access policy branches |
| `table` | Key and value types, records, source and version | Data groups, address and port lists |
| `code` | Language, source digest, references and requirements | iRules, PEM filters, branch expressions |
| `listener`, `backend`, `name` | Address and port, members and health, published name and targets | Virtual servers, pools, wide IPs and their equivalents |

Views answer questions such as these:

- Which rules send traffic to this pool?
- What changed in this policy?

Views do not translate a rule from one module to another, because the meanings are different. To express one intent in more than one way, use a [composite kind](#composite-kinds).

### How the main modules fit

| Module | Typical kinds | Attached through | Takes effect | Release controls |
|---|---|---|---|---|
| LTM | `ltm/virtual`, `ltm/pool`, `ltm/rule`, `ltm/profile/*`, `ltm/policy` | Fields of the virtual server | On commit. You must publish a draft LTM policy. | Weights, pool selection, availability of members and virtual servers |
| GTM | `gtm/wideip/*`, `gtm/pool/*`, `gtm/server` and its virtual servers | Wide IP to pool to virtual server of a GTM server to listener | On commit and after propagation through the GTM sync group. Cached answers stay for their TTL. | Pool and member ratios, availability |
| APM | `apm/profile/access`, `apm/policy/access-policy`, `apm/aaa/*`, `apm/sso/*`, `apm/resource/*` | Access profile and per-request policy on the virtual server | After the apply of the access policy. An explicit policy for existing sessions is necessary. | Profile selection. Split traffic at the listener or pool. |
| AFM | `security/firewall/policy` and its rules, rule lists, address and port lists, schedules, `security/nat/policy` | Enforced and staged policies on the global rules, a route domain, a virtual server or a self IP. The management port has inline rules only. | After the device compiles and deploys the rules, a few seconds after the commit. A device can hold both steps until a person runs them. See [apply cycles](layers.md#apply-cycles). | Absent, staged, enforced |
| Advanced WAF | `asm/policy` and its referenced sets | LTM policy rule and web security profile on the virtual server | After the apply of the policy | Transparent, blocking, and policy selection |
| PEM | `pem/policy`, `pem/listener`, `pem/profile/spm`, endpoints for forwarding and service chains | Enforcement profile on a virtual server. A policy is global, is set for each subscriber, or is selected at run time by a policy server. | On commit. The pack states the effect on existing subscriber sessions. | Policy selection, rule order and rate limits |
| Platform | `net/*`, `sys/file/*`, `sys/provision` | Prerequisites | Different for each kind | None. Usually borrowed. |

iRules and data groups belong to the LTM pack. [Policies, iRules and data](policy-content.md) describes them. If a necessary module is not provisioned on a target, the target is not eligible. The plan for an application never changes provisioning, because that change can restart services.

Other modules use the same interface, such as SSL Orchestrator, carrier-grade NAT, and bot or DoS profiles.

### Policy apply

In some modules, the stored configuration and the active configuration are different. A successful write proves only that the device stored the change. The apply of an access policy or WAF policy is a separate step. The publication of an LTM policy draft is also a separate step. This step runs after all related writes and before any exposure. After the step, make sure that the active version is correct.

Advanced WAF policies are also outside BIG-IP transactions. On BIG-IP 21.1, a WAF change with a transaction ID takes effect immediately. The change stays after the transaction is cancelled.

- Plan each WAF change as a separate step with its own saved value and inverse.
- Never put a WAF change in a step that promises to commit or fail as one unit.
- Include an apply in the inverse, because a restored value takes effect only after another apply.
- Group the edits to one policy, so that it is applied once.

In these documents, *activation* means the exposure of traffic, which is a separate step.

### Controls

Weighted traffic is one way to release a change. A control point has a type, a target and an ordered or weighted set of settings. The target can be a field, a slot, a link setting, a part or a table record. If a key contains dots, put it in brackets, as in `hosts.records["api.example.net"]`.

| Type | Examples | Rollback |
|---|---|---|
| Weighted | Pool split, GTM ratio | Previous verified weights |
| Selection | Pool, access profile, WAF policy or iRule of a virtual server | Previous target, which stays available until the window closes |
| Mode | Firewall from staged to enforced, WAF from transparent to blocking | Previous mode |
| Availability | Enable, disable or drain a member, virtual server or wide IP | Previous state |

A stage can set more than one control. If the controls affect the same path, they must have an explicit order.

A move to a weaker security mode decreases protection, also during rollback. The policy names the persons who can approve this move. The policy also states if an automatic rollback can do it. Without that permission, rollback restores the traffic routing and holds the security mode until a person decides.

#### How a split becomes device changes

A control names the logical decision that a release changes. A **mechanism** is the versioned implementation of that decision in a pack. An application can request a permitted mechanism, or let the estate policy select one deterministically. Record the selected mechanism for each placement. A single pool reference is sufficient for a selection control. A weighted control on that slot must have a mechanism that can distribute traffic across the collected backends.

For example, `checkout-split@1` is a mechanism in a customer pack. During the rollout, it keeps blue as the single default pool of the virtual server. It attaches these two items:

- a reviewed iRule with explicit bindings to the two pools
- a data group record that gives the green share of new eligible connections in basis points

The implementation must take into account persistence, rule priority, earlier policy decisions and all traffic that bypasses it. While a reference to a pool exists, the pool stays a dependency, also at zero weight.

| Phase | Expected preview for the east site on each independent T1 peer |
|---|---|
| Prepare | Resolve separate blue and green member sets in east. Show the two pool paths, rule digest, attachment order, table key, owners and the baseline for each peer. Create or qualify the resources with green at zero. |
| Attach | Treat the attachment as possible exposure. Make sure that the initial path and the effective rule are correct on the two peers. If a split already exists, it must match the verified initial checkpoint. |
| Ramp | Change the record from 0 to 500. The requested and effective allocations are 9,500 blue and 500 green. West does not change. Examine each peer, and measure the serving path separately. |
| Recover | If there is a failure, stop the promotion and inspect uncertain submissions. Restore the previous verified record of each changed peer. Examine the routing, and drain green before you remove dependencies. If you also roll back the preparation, restore the previous attachment. |

The initial setting describes the necessary initial allocation. It never authorises the reset of an existing distribution. A resumed run starts at its saved checkpoint. After a move to 100% green, a separate verified cutover is necessary before retirement. The cutover removes each fallback reference and each code reference to blue.

A pack must declare these properties of its mechanism:

- the selection unit, the eligible population and the granularity
- the permitted transitions, the dependencies and the exposure points
- the readback, the convergence, the drain and the inverse

The [planner](planning.md#how-the-planner-compiles-a-plan) rejects an unavailable mechanism, destinations that it cannot distinguish, and an unsafe intermediate state. It never silently uses an immediate switch instead of a gradual change.

### Sync domains

One device can belong to more than one replication group. LTM folders use their device group. GTM configuration uses the GTM sync group, which can include different devices. A device group has a separate setting for the replication of WAF policies.

The pack states the domain for each kind, and the inventory supplies the members. Thus a configuration authority is one sync domain on one set of devices. It is not a module or a full device.

## How packs follow BIG-IP changes

The core has no list of modules, kinds, profiles, protocols or policy actions. All of these are data in versioned packs. Thus most changes are only a pack update, and the code of the planner does not change.

| What changes | Result |
|---|---|
| New field on a known kind | The library immediately reads the field, keeps it and lists it as unmodelled. A minor pack release can describe it. To manage the field, you must have [evidence for each operation](shared-catalogue.md#coverage-by-operation). |
| New profile or monitor type | The [family](#kind-families) recognises it. You can borrow and attach it immediately. You can manage it after that kind is qualified. |
| New protocol | Protocols are open names. A listener is valid if the target advertises the protocol and the necessary profiles. |
| New policy condition, action or agent | It is a new alternative in a choice. A read keeps an unknown alternative exactly as it is. You cannot write it until the pack supports it. |
| New module or policy language | A new pack. It can start with documents and add structured form later. |
| Changed default | The plan records the effective value and the version that it came from. The library reports a difference between versions. |
| Removed or replaced feature | The pack gives the last supported version and the replacement, if any. The library reports the affected components before an upgrade. |

Readers are tolerant and writers are strict. An unknown value never makes an object unreadable. The library never discards the value, guesses it or converts it to a known value.

### Kind families

Many kinds are different only in their fields. A pack can describe a family once and generate its members from the catalogue. Of the 61 LTM profile pages in the catalogue, 58 share the same parent setting, `defaultsFrom`. All 71 LTM and GTM monitor pages also share it.

```yaml
family: ltm/profile/*
trait: profile
shared-fields:
  defaults-from: {shape: reference, to: same-kind}
  description: {shape: scalar, type: string}
members: {from: catalogue}
```

A family supplies identity, naming, inheritance, attachment and comparison. Compare the fields that are set on the object. Also compare the effective values that the object inherits from its parent, because a change to a parent profile changes each child.

### Versions and mixed estates

Each kind, field and choice records the BIG-IP versions and modules that support it. One application can run on more than one version, so validate a component separately for each target. If a target does not have a necessary feature, the target is not eligible. As an alternative, a component or field can use a `when` condition. We recommend conditions on capabilities, such as `target.has('http3')`, instead of conditions on version numbers.

Before a software upgrade, compare each managed or adopted resource with the pack for the new version. Report these items:

- removed kinds
- changed defaults
- fields for which a decision is necessary
- stored rollback values that the new version can reject

After the upgrade, observe all resources again. Qualify each operation before you write. Evidence from the old version does not apply to the new version.

### How to extend an existing pack

A pack can extend a kind that it does not own. It can add fields, choice alternatives, slots and controls. Each added name starts with the name of the pack. The pack cannot change the meaning of anything that is already defined. Thus a site can support a hotfix, a new feature or an internal convention without a fork of the supplied pack. If the original pack later adds the same field, a migration moves the prefixed field to it.

### Version rules

- The document, the pack interface and each pack have separate versions. An application names the major version of each pack that it uses.
- A minor pack release can add fields, alternatives and kinds. A release that removes one of these, or changes its meaning, default or identity, must be a major release.
- A major release supplies a migration. The migration rewrites the document offline and reports all content that it cannot convert. Planning and execution never migrate a document.
- A plan records the exact pack versions. A pack update affects only new plans.
- New shapes are rare and change the version of the pack interface. Add a shape only if more than one module must have it.

Pack data is the reviewed layer of the [shared catalogue](shared-catalogue.md#sources). The catalogue also generates the bindings and the manuals. To make a pack for a BIG-IP version:

1. Generate a first draft from the route and field catalogues for that version. These catalogues give names, types, defaults and access flags.
2. Review the differences from the previous version.
3. Write and test the references, choices, normalisation and policy apply. The catalogues do not give these.
4. Qualify read, write, policy apply and inverse for each module before a live write.

The catalogue inputs are REST v21 and tmsh v17. Each supported version must have its own inventory. The published REST v21 catalogue does not list the WAF policy routes below `/mgmt/tm/asm`, but BIG-IP 21.1 serves them. The Advanced WAF adaptor must qualify these routes.

## Validation

Validation runs at three points in [plan compilation](planning.md#how-the-planner-compiles-a-plan). Each pass returns the checks that remain, with the source paths that introduced them.

1. **Before placement.** Record the exact pack and composite versions, and resolve imports. Expand parameter-only branches and literal dimensions. Examine schemas, choices, parts, declared references, slot traits and control types. Reject unknown names and expansion cycles. Keep placement dimensions, target conditions and unresolved cardinalities as explicit constraints.
2. **For each candidate.** Bind its dimension values and evaluate the target conditions. Select composite implementations and resolve selectors. Validate concrete values, reference alignment, authority scope, order and cardinality. Include bridges, implicit objects and control mechanisms in the capacity and capability checks.
3. **On the complete assignment.** Examine the references between targets. For each control, examine the start, the intermediate settings and the rollback path. After naming, examine the exact native actions, permissions and inverses. An executable plan must not contain a deferred check.

Return all diagnostics together, with the source path, component, instance and rule. Generate a JSON Schema for the document and for each pack from the shared catalogue. Then editors and pipelines can validate a document without the planner.
