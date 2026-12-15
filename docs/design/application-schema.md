# Application schema

**Proposed design** · [Workspace](workspace.md) · [Naming and ownership](naming.md) · [Planning rules](planning.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

An application is a set of components, the references between them and the places they run. A component can come from any BIG-IP module: LTM, GTM, APM, AFM, Advanced WAF or one added later. The core schema has no knowledge of individual modules. **Module packs** describe the kinds each module provides. The packs supplied with this project use the same interface as a customer's own.

| Layer | Written by | Contains |
|---|---|---|
| Application | Application, security and network teams | Components, references, dimensions, labels and constraints |
| Resource graph | Planner, or a host that supplies it directly | One typed resource per instance with its native key, desired value, dependencies and control points |
| Operations | Module pack and driver | Checked writes, policy apply, verification and their inverses |

## Application document

This example uses five modules across several sites. Field names are proposed.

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
      pool: backend
      profiles: [client-tls, http]
      apm.access: login
      awaf.policy: protection
      afm.enforced: perimeter
  backend:
    kind: ltm/pool
    role: edge
    for_each: [site, cohort]
    spec:
      members: {select: {app: checkout}, port: 8443}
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
    spec:
      policy: {artifact: "sha256:<digest>", format: apm-export}
  protection:
    kind: asm/policy
    role: edge
    for_each: [site]
    spec:
      document: {artifact: "sha256:<digest>", format: awaf-json}
      enforcement: transparent
release:
  controls:
    traffic: {at: entry.pool, over: cohort, type: weighted}
    waf-mode: {at: protection.enforcement, type: mode}
  stages:
    - {traffic: {green: 500}, where: {site: east}}
    - {traffic: {green: 10000}}
    - {waf-mode: blocking}
```

The same document describes a single listener on one HA pair if `public-name` and `answers` are removed. No module, tier or DNS name is mandatory. In a release stage, `where` limits the change to chosen dimension values. Without it, the stage covers every instance.

| Component field | Meaning |
|---|---|
| `kind` | A registered kind. Native kinds use the tmsh path, such as `ltm/virtual`, `gtm/wideip/aaaa`, `security/firewall/policy` or `asm/policy`. Packs use product names. |
| `role` | Where it runs, resolved through the [role catalogue](planning.md#configuration-axes). A borrowed component without a role resolves on each consumer's own authority. |
| `for_each` | Dimensions over which the component repeats |
| `spec` | Desired fields, validated against the kind's schema |
| `uses` | References to other components, grouped by slot |
| `name` | An explicit native path. Otherwise the [naming policy](naming.md#naming-policy) or an existing name binding supplies it. |
| `management` | [Management mode](planning.md#configuration-axes), `managed` by default |
| `labels`, `requires`, `constraints` | Selection keys, capabilities beyond those implied by the kind, and placement limits |

### References and slots

A kind declares named slots. Each slot states the **traits** it accepts, its cardinality, whether order matters, and whether a reference may cross authorities. `ltm/virtual.pool` accepts anything with the `backend` trait. A new kind that declares the trait can fill the slot with no change to the LTM pack.

A pack can contribute slots to another pack's kind, prefixed with the contributing pack's name. The LTM pack therefore needs no knowledge of APM, AFM or Advanced WAF. Two packs cannot contribute the same slot.

Some references need an object between the two ends. The pack declares this as a **bridge**. A GTM pool member that refers to a virtual needs an entry under the GTM server for that device. A WAF policy on a virtual needs an LTM policy rule and the web security profile. The plan shows every bridge object and whether it is created, adopted or borrowed. If the application already defines an LTM policy for that virtual, the pack adds its rule or rejects the combination. It never replaces the existing policy.

### Dimensions

A dimension is a named set such as site, cohort, peer, region or customer. Its values come from placement, inventory labels or a literal list. Users can define their own. A component creates one instance per combination of its `for_each` values.

References **align on shared dimensions and collect over the rest**. In the example, `entry` at the east site refers to the two `backend` instances at east, one for each cohort. `answers` has no dimensions, so it collects `entry` from every site. If the collected set exceeds the slot's cardinality, a release control must choose between the values. Otherwise validation fails and names the component, slot and dimension. If only the consumer has a dimension, all of its instances share the one target, which must be available to each consumer's authority.

### Values

| Value | Treatment |
|---|---|
| Literal | Checked and normalised by the kind's schema |
| `{parameter: name}` | Resolved through the [scope chain](planning.md#rules-and-planner-extensions), recorded with its source |
| `{select: labels}` | Resolved from inventory. Pinned in the plan with the selection evidence |
| `{allocate: pool}` | Reserved from an address or capacity provider. Kept across later plans |
| `{artifact: digest, format}` | Content-addressed document, such as an iRule, WAF policy or exported access policy. The pack validates it and extracts its references. |
| `{secret: name}` | Resolved only at the worker. Compared by version or fingerprint, never by value |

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

A component whose `when` condition is false is left out. References to it are dropped if the slot is optional. Otherwise validation fails. Expansion is deterministic, has a depth and size limit, and happens before placement. The plan shows the expanded components and the composite version that produced them. Logical IDs include the composite's component name, so an upgraded composite keeps the identity of unchanged parts. The core supplies a few examples and gives them no special treatment.

### Sharing between teams

An application lists the components it shares under `exports`. Another imports one by application and component ID, as with `perimeter` above. The consumer can attach the resource and depend on its readiness. It cannot change it. The exporting team sees its consumers before a change or retirement. This lets a security team own WAF and firewall policies, an identity team own access profiles, and an application team own its listener and pools.

## Module packs

A pack is a versioned bundle with a portable description and, where needed, planning code. The worker has a matching adapter. Most of a pack is data.

| A pack declares | Purpose |
|---|---|
| Kinds and field schemas | Types, defaults, field classes, limits and supported versions |
| Keys and namespaces | Native path, parent kind, name rules, and which kinds share a namespace |
| Traits, slots and bridges | What can refer to what, and the objects between them |
| Normalisation | Canonical form of every comparable field. Required for both desired and observed values. |
| Reference extraction | Links held in text or documents, including iRules, LTM policies and access policies |
| Implicit objects | Objects the device creates as a side effect, such as nodes and virtual addresses |
| Policy apply | The operation that makes a stored change take effect, and how to verify the active version |
| Controls | Fields a release can ramp, select or move through modes |
| Sync domain | Which replication group carries the kind |
| Requirements | Module provisioning, licence, device version and driver capabilities |
| Inverse and retirement rules | How to restore, what cannot be restored, and when removal is safe |

A **generic catalogue pack** gives every kind in the REST route catalogue an identity and an observe-only mode. Discovery, references and borrowing therefore work before a module has a dedicated pack. Writing requires an adapter qualified for that kind and device version.

### How the main modules fit

| Module | Typical kinds | Attached through | Takes effect | Release controls |
|---|---|---|---|---|
| LTM | `ltm/virtual`, `ltm/pool`, `ltm/rule`, `ltm/profile/*`, `ltm/policy` | Virtual fields | On commit. A draft LTM policy must be published. | Weights, pool selection, member and virtual availability |
| GTM | `gtm/wideip/*`, `gtm/pool/*`, `gtm/server` and its virtuals | Wide IP to pool to server virtual to listener | On commit and propagation through the GTM sync group. Cached answers last for their TTL. | Pool and member ratios, availability |
| APM | `apm/profile/access`, `apm/policy/access-policy`, `apm/aaa/*`, `apm/sso/*`, `apm/resource/*` | Access profile and per-request policy on the virtual | After the access policy is applied. Existing sessions need an explicit policy. | Profile selection. Split traffic at the listener or pool. |
| AFM | `security/firewall/policy`, rule, address and port lists, `security/nat/policy` | Staged and enforced fields on a virtual, self IP or route domain, or global rules | After rule compilation, which a device can defer | Absent, staged, enforced |
| Advanced WAF | `asm/policy` and its referenced sets | LTM policy rule and web security profile on the virtual | After the policy is applied | Transparent, blocking, and policy selection |
| Platform | `net/*`, `sys/file/*`, `sys/provision` | Prerequisites | Varies | None. Usually borrowed. |

Other modules, including PEM, SSL Orchestrator and bot or DoS profiles, use the same interface. A missing provisioned module makes a target ineligible. Planning an application never changes provisioning, because that can restart services.

### Policy apply

For several modules, stored configuration and active configuration differ. A successful write proves only that the change is stored. Applying an access or WAF policy, or publishing an LTM policy draft, is its own step. It runs after all related writes and before any exposure. Verify the active version. Restoring the stored value needs another apply, so the inverse includes it. Group edits to the same policy so that it is applied once. In these documents, *activation* means exposing traffic, which is a separate step.

### Controls

Weighted traffic is one way to release a change. A control point has a type, a target and an ordered or weighted set of settings.

| Type | Examples | Rollback |
|---|---|---|
| Weighted | Pool split, GTM ratio | Previous verified weights |
| Selection | Virtual's pool, access profile, WAF policy or iRule | Previous target, retained until the window closes |
| Mode | Firewall staged to enforced, WAF transparent to blocking | Previous mode |
| Availability | Enable, disable or drain a member, virtual or wide IP | Previous state |

A stage can set several controls. They still need an explicit order when they affect the same path. Moving to a weaker security mode reduces protection, even during rollback. The policy names who may approve it and whether an automatic rollback may do so. Without that permission, rollback restores traffic routing and holds the security mode for a decision.

### Sync domains

One device can belong to several replication groups. LTM folders follow their device group. GTM configuration follows the GTM sync group, which can include different devices. WAF policy replication is enabled separately on a device group. The pack states the domain for each kind, and inventory supplies the members. A configuration authority is therefore one sync domain on one set of devices. It is not a module or a whole appliance.

## Validation

1. Resolve pack and composite versions. Reject unknown kinds, fields, slots and traits.
2. Expand composites, dimensions and imports. Reject cycles in expansion and unresolved references.
3. Check each `spec` against its schema. Normalise values.
4. Check slot traits, cardinality, order and authority scope. Add bridges and implicit objects.
5. Check that every control has a legal starting setting, an ordered path and a rollback setting.
6. Pass the graph to [naming](naming.md) and [planning](planning.md#compiling-a-plan).

Return all diagnostics together with the source path, component, instance and rule. Publish a JSON Schema for the document and for each pack, so editors and pipelines can validate without running the planner.

## Starting point

Current managed reads cover virtuals, pools, iRules and TCP monitors. Archive reads also cover GTM pools and wide IPs. WAF and firewall objects can only be borrowed. The pinned v21 REST catalogue lists LTM, GTM, APM and firewall resources. Its few `/mgmt/tm/asm` routes exclude policies, so the Advanced WAF adapter must qualify another route set or the tmsh `asm policy` component. Each module needs its own read, write, policy apply and inverse tests before a live write.
