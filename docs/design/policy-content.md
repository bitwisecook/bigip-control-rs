# Policies, iRules and data

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Workspace](workspace.md) · [Application schema](application-schema.md) · [Shared catalogue and bindings](shared-catalogue.md) · [Naming and ownership](naming.md) · [Planning rules](planning.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

This page shows how the application schema describes real BIG-IP policies. It uses the [shapes](application-schema.md#shapes), [parts](application-schema.md#parts) and [content forms](application-schema.md#content-forms) of the schema. The core has no special rules for these policies.

| Content | Recommended form | Reason |
|---|---|---|
| LTM policy | Structured | It is small, and its rules refer to pools and other policies. |
| Access policy | Structured, or a document | It is a graph of many objects. Use the export until the pack understands each part. |
| WAF policy | Structured, or a document with overrides | The catalogue describes each part, so the adaptor understands both forms. A document suits a policy that a security team keeps. |
| Firewall policy | Structured | Its rules have an order and refer to shared lists. |
| PEM policy | Structured | Its rules refer to endpoints, rate limits and filters. |
| iRule | Code | It is source text with references to other objects. |
| Data group | Table | It is often shared, large or updated outside releases. |

## LTM policies

```yaml
host-policy:
  kind: ltm/policy
  role: edge
  for_each: [site]
  spec:
    strategy: first-match
    rules:
      - id: api
        match:
          - {http-host: {equals: [api.example.net]}}
        actions:
          - {forward: {pool: {ref: api-backend}}}
          - {waf: {policy: {ref: protection}}}
      - id: default
        actions:
          - {forward: {pool: {ref: backend}}}
```

The catalogue lists approximately 110 fields for one policy action. Many of these fields are flags that have a meaning only in combination. The pack shows them as choices, so you cannot write an invalid combination. For example, the stored flags `forward` and `select` with a `pool` become one `forward` action.

`strategy` refers to a strategy object. You can write a built-in strategy by name. Rules are parts that the policy object contains. Edit a draft, then publish it with a [policy apply](application-schema.md#policy-apply) step.

## Access policies

An access policy is a graph. Each item runs its agents, and then follows the first branch that has a true condition.

```yaml
login-policy:
  kind: apm/policy/access-policy
  role: edge
  for_each: [site]
  spec:
    start: logon
    items:
      logon:
        agents: [{logon-page: {}}]
        next: [{to: directory}]
      directory:
        agents:
          - {aaa-active-directory: {type: auth, server: {ref: corp-directory}}}
        next:
          - to: allow
            caption: Successful
            when:
              code: "expr { [mcget {session.ad.last.authresult}] == 1 }"
              language: apm-expression
          - {to: deny}
      allow: {ending: allow}
      deny: {ending: deny}
```

- Items, agents and endings are [parts](application-schema.md#parts). BIG-IP stores each part as a separate object. Macros and per-request subroutines are separate components that an item can call.
- The catalogue documents 65 agent types. Each type is an alternative in one choice. If the pack does not know an agent, it shows the agent and does not change its object. You can still change other items.
- BIG-IP also stores an entry item, which has no agent. The pack creates this item from `start`.
- BIG-IP tries the branches in order. Captions and colours are ordinary fields, so a conversion keeps them.
- Validation rejects a branch to a missing item and a loop without a limit. An item that no branch can reach causes only a warning, because policies that operate correctly contain such items.
- Customisation groups, such as the text of a logon page, are also parts. Their files and images are documents.
- AAA servers, SSO settings, access lists and webtops are components, so teams can share them.
- Write all parts, then apply the policy once. Make sure that the active version is correct. The plan states what occurs to sessions that started under the previous policy.

The REST catalogue gives branch rules only as a string. The saved configuration shows their full structure. The conversion to structured form is not qualified for macros, loops or per-request subroutines. Before you let the structured form write, qualify the conversion with real examples of these.

## Advanced WAF policies

The catalogue describes every part of a WAF policy, generated from the entity schema of each build, as [Advanced WAF](layers.md#advanced-waf) says. Thus a policy can be structured, a vendor document, or a document with structured overrides. The adaptor reads each form into the same parts, so a plan shows each change by field.

```yaml
protection:
  kind: asm/policy
  role: edge
  for_each: [site]
  spec:
    template: rapid-deployment
    enforcement: blocking
    urls:
      - {name: /health, protocol: https, methods: [GET]}
    signature-sets:
      - {set: {ref: generic-detection}, alarm: true, block: true}
```

A document with overrides:

```yaml
protection:
  kind: asm/policy
  role: edge
  for_each: [site]
  document: {artifact: "sha256:<digest>", format: awaf-json}
  spec:
    enforcement: transparent
    overrides:
      - {allow-url: {path: /health, methods: [GET]}}
```

- Validate a document or a structured policy with the catalogue of the target build. Overrides are typed fields of the parts. Thus you can make a small application change without a new copy of the policy.
- A write stores the change, and an apply puts it into effect. The plan applies each policy once, after all its edits. See [apply cycles](layers.md#apply-cycles).
- Learned suggestions and signature updates belong to the device or to a security team. Reports show them separately from drift.
- You can also export a policy that learns automatically, review it, and promote it as a new document.
- A rule of an LTM policy attaches a WAF policy to a virtual server. Other rules and iRules can also select a WAF policy. All of these count as consumers.

## iRules

An iRule is a component of kind `ltm/rule`. Its source is a code value.

```yaml
host-routing:
  kind: ltm/rule
  role: edge
  for_each: [site]
  spec:
    source:
      artifact: "sha256:<digest>"
      language: irule
      bind:
        /Common/checkout-pool: {ref: backend}
        /Common/checkout-hosts: {ref: hosts}
      may-use:
        - {kind: ltm/pool, select: {app: checkout}}
```

**References.** The source stays a valid iRule that you can test and lint alone. `bind` links a name in the source to a component. The renderer replaces that name with the real BIG-IP name of the component. It does this only where an analyser recognises the name as an object argument. It never does a plain text search.

If a literal name has no binding, the plan reports it and treats the object as borrowed. A name that the code builds at run time cannot be traced. Thus `may-use` declares the objects that such a name can select. Those objects are protected from rename and retirement.

**Requirements.** Events and commands imply profiles and modules. For example, `HTTP_REQUEST` must have an HTTP or FastHTTP profile, and `ACCESS::` commands must have APM. Before a write, compare these requirements with each virtual server.

**Order.** If a virtual server has more than one iRule, the iRules run in a defined order for each event. The slot is an ordered list. If a priority in the source overrides that order, report it.

**Releases.** Give each version its own object, and change the version that the virtual server uses. This is a [selection control](application-schema.md#controls) with a simple rollback. If you edit a shared iRule in place, you affect each virtual server that uses it at the same time. The timing samples of a rule can supply a performance gate.

**Runtime state.** Session tables, persistence records and static variables are not configuration. They are never captured or restored. List the table names that an iRule uses. If two versions that run together share a table name, give a warning.

**Analysers.** A replaceable `CodeAnalyser` examines references and requirements. The Tcl analyser finds static data group references and leaves computed names unknown. It also knows the profiles that each event implies. It has its own licence, so it is an optional feature. Without an analyser, only the declared `bind` and `may-use` entries are known, and the plan states this.

The same code value describes PEM Tcl filters, access policy expressions and iCall scripts. If an iRule uses `call` to run a procedure in a library, this is a reference to another iRule. An iRules LX workspace is a document, and its policy apply step publishes the plugin.

## Data groups and other tables

```yaml
hosts:
  kind: ltm/data-group/internal
  role: edge
  for_each: [site]
  spec:
    key: string
    records:
      api.example.net: v2
      www.example.net: v1
    unlisted: preserve
```

A data group is a table. Address lists, port lists and URL lists use the same shape.

- **Sources.** Records can be inline, a file, a selection from inventory, or a named feed from another system. The plan records the exact version of a feed.
- **Shared tables.** Ownership can apply to individual records. `unlisted` states if records from other sources are kept, reported or removed. The default, `preserve`, keeps them. Thus an emergency block entry from an operator stays after a release.
- **Differences.** Compare by key, and show added, changed and removed records. For a large table, compare the digest first.
- **Updates.** The adaptor states if it can change one record or must replace the full table. For a replacement, obey the [shared write contract](naming.md#shared-writes) for the change and for its inverse. Put a fence on the full table, and merge only approved entries.
- **Internal or external.** An external data group must have a file upload, and then a change to the object that uses the file. These are two steps with one inverse. A change between internal and external is a replacement, because they are different kinds.
- **As a control.** If an iRule reads a split, a mode or a list of permitted entries from a data group, the record can be a release control. The plan must then have a declared meaning and range for that record. It must also have evidence that the iRule obeys the record.

Data that changes at intervals of a few minutes is operational. Keep its feed outside releases. Monitor the age and size of the data instead.

## PEM policies

```yaml
video-policy:
  kind: pem/policy
  role: subscriber-edge
  published-name: policy-server
  spec:
    rules:
      shape-video:
        precedence: 100
        match:
          - {classification: {category: video}}
        actions:
          - {rate-limit: {downlink: {ref: video-rate}}}
      optimise-web:
        precedence: 200
        match:
          - {flow: {protocol: tcp, port: 80}}
        actions:
          - {service-chain: {ref: optimiser-chain}}
```

PEM rules are a map, and their `precedence` field sets the order. Their endpoints, service chains, rate limits and report formats are components. Filters can be structured or Tcl code.

PEM has one important difference. A policy can apply to all subscribers, to named subscribers, or to a session when a policy server requests the policy by name. In the last case, no BIG-IP object refers to the policy. Its name is an interface with another system. Mark it with a [published name](naming.md#published-names). Then the policy is never renamed or retired only because no reference was found.

The same rule applies to access policy resources that are assigned during login.

The plan states if existing subscriber sessions keep their policy, are evaluated again or must end. If the policy server supports it, release by selection for a subset of subscribers.

## Abstractions for application teams

Most application teams do not have to know these details. A composite kind can state the intent and let a platform team select the implementation.

```yaml
kind: acme/host-routing
parameters:
  routes: {shape: table, key: string, value: {shape: reference, trait: backend}}
implementations:
  - id: policy
    when: "size(routes) <= 50"
    uses-kinds: [ltm/policy]
  - id: irule
    uses-kinds: [ltm/rule, ltm/data-group/internal]
```

An application then writes only its hosts and backends.

```yaml
routing:
  kind: acme/host-routing
  spec:
    routes:
      api.example.net: {ref: api-backend}
      www.example.net: {ref: backend}
```

Use the first implementation that has a true condition and kinds that the target supports. The plan shows the selected implementation and everything that it creates. Later plans keep the same implementation until a person requests a change. Thus, if you add one more host, the plan does not replace a policy with an iRule. A change of implementation is a planned replacement.

## How to add a policy type

To write a pack for a policy type that this page does not include, answer these questions:

1. What are its objects, and which objects are parts of another object?
2. Which choices, maps and references describe it? Which field sets the order?
3. What can attach to it, and can something outside BIG-IP select it?
4. When does a change take effect, and what occurs to existing sessions?
5. Which content changes without a release, and who owns that content?
6. What can a release control, and what is its inverse?
7. Which form can the pack support first: existing, document or structured?

If the shapes do not agree with the answers, extend the shapes in a general way. Do not add a rule to the core for one module.
