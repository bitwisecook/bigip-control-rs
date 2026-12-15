# Policies, iRules and data

**Proposed design** · [Workspace](workspace.md) · [Application schema](application-schema.md) · [Shared catalogue and wrappers](shared-catalogue.md) · [Naming and ownership](naming.md) · [Planning rules](planning.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

This page shows how the [shapes](application-schema.md#shapes), [parts](application-schema.md#parts) and [content forms](application-schema.md#content-forms) of the application schema describe real BIG-IP policies. Field names in the examples are proposed. Nothing here needs special handling in the core.

| Content | Recommended form | Reason |
|---|---|---|
| LTM policy | Structured | Small, and its rules refer to pools and other policies |
| Access policy | Structured, or a document | A graph of many objects. Use the export until every part is understood. |
| WAF policy | Existing, or a document with overrides | Very large, with a vendor format that changes between versions |
| Firewall policy | Structured | Ordered rules that refer to shared lists |
| PEM policy | Structured | Rules that refer to endpoints, rate limits and filters |
| iRule | Code | Source text with references to other objects |
| Data group | Table | Often shared, large or updated outside releases |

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

The catalogue lists about 110 fields for one policy action, many of them flags that only make sense together. The pack presents them as choices, so an invalid combination cannot be written. For example, the stored flags `forward` and `select` with a `pool` become one `forward` action. `strategy` refers to a strategy object. Built-in strategies can be written by name. Rules are parts stored inside the policy. Edit a draft, then publish it with a [policy apply](application-schema.md#policy-apply) step.

## Access policies

An access policy is a graph. Each item runs agents and then follows the first branch whose condition is true.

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

- Items, agents and endings are [parts](application-schema.md#parts), each stored as its own BIG-IP object. Macros and per-request subroutines are separate components that an item can call.
- The catalogue documents 65 agent types. Each is an alternative in one choice. An agent the pack doesn't know is shown and its object is left untouched. Other items can still be changed.
- BIG-IP also stores an entry item, which has no agent. The pack creates it from `start`.
- Branches are tried in order. Captions and colours are ordinary fields, so a conversion keeps them.
- Validation rejects a branch to a missing item and a loop without a limit. An item that cannot be reached is a warning, because working policies contain them.
- Customisation groups, such as the text of a logon page, are parts too. Their files and images are documents. AAA servers, SSO settings, access lists and webtops are components, so teams can share them.
- Write all parts, apply the policy once and verify the active version. The plan states what happens to sessions that started under the previous policy.

The REST catalogue exposes branch rules only as a string, but saved configuration shows their full structure. A trial conversion of the six sample policies in the pinned `tcl-lsp` fixtures rendered each one back without loss. None of them uses macros, loops or per-request subroutines. Collect real examples of those before allowing the structured form to write.

## Advanced WAF policies

Use an existing policy, or supply the vendor's own declarative document. Remodelling every signature, URL and parameter would copy a large format that F5 already maintains.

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

- Validate the document against the vendor schema for the target version. Overrides are typed choices, so a small application change doesn't need a new copy of the policy.
- Learned suggestions and signature updates belong to the device or to a security team. They are reported separately from drift. A policy that learns automatically can also be exported, reviewed and promoted as a new document.
- A policy can be selected by an LTM policy or an iRule as well as by its usual attachment. All of these count as consumers.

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

**References.** The source stays a valid iRule that can be tested and linted alone. `bind` links a name in the source to a component. Rendering replaces that name with the component's real BIG-IP name, only where an analyser recognises it as an object argument. It is never a plain text search. A literal name with no binding is reported and treated as borrowed. A name built at run time cannot be traced, so `may-use` declares the objects it might select. Those objects are protected from rename and retirement.

**Requirements.** Events and commands imply profiles and modules. For example, `HTTP_REQUEST` needs an HTTP or FastHTTP profile, and `ACCESS::` commands need APM. Check these against each virtual before any write.

**Order.** Several iRules on a virtual run in a defined order for each event. The slot is an ordered list. Report when a priority in the source overrides that order.

**Releases.** Give each version its own object and change which one the virtual uses. This is a [selection control](application-schema.md#controls) with a simple rollback. Editing a shared iRule in place affects every virtual that uses it at once. Existing rule timing samples can supply a performance gate.

**Runtime state.** Session tables, persistence records and static variables are not configuration. They are never captured or restored. List the table names an iRule uses, and warn when two versions running together share one.

**Analysers.** Reference and requirement checks come from a replaceable `CodeAnalyser`. The existing Tcl tooling already finds static data group references, leaves computed names unknown and knows the profiles implied by each event. It has its own licence, so it is an optional feature. Without an analyser, only declared `bind` and `may-use` entries are known, and the plan says so.

The same code value describes PEM Tcl filters, access policy expressions and iCall scripts. Libraries called with `call` are references to other iRules. An iRules LX workspace is a document, and publishing its plugin is the policy apply step.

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

- **Sources.** Records can be inline, a file, a selection from inventory, or a named feed from another system. A feed is pinned by version when the plan is made.
- **Shared tables.** Ownership can apply to individual records. `unlisted` says whether records from elsewhere are preserved, reported or removed. The default is to preserve them, so an operator's emergency block entry survives a release.
- **Differences.** Compare by key and show added, changed and removed records. Compare very large tables by digest first.
- **Updates.** The adapter says whether it can change one record or must replace the whole table. For a replacement, follow the [shared write contract](naming.md#shared-writes) in both directions. Fence the full table and merge only approved entries.
- **Internal or external.** An external data group needs a file upload and then a change to the object that uses it. These are two steps with one inverse. Switching between internal and external is a replacement, because they are different kinds.
- **As a control.** If an iRule reads a split, mode or allow list from a data group, the record can be a release control. The plan then needs a declared meaning and range for that record, and evidence that the iRule obeys it.

Data that changes every few minutes is operational. Keep its feed outside releases and monitor its age and size instead.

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

PEM rules are a map ordered by their `precedence` field. Their endpoints, service chains, rate limits and reporting formats are components. Filters can be structured or Tcl code.

PEM adds one important difference. A policy can apply to all subscribers, to named subscribers, or to a session when a policy server asks for it by name. In the last case, no BIG-IP object refers to the policy. Its name is an interface with another system. Mark it with a [published name](naming.md#published-names), so that it is never renamed or retired just because no reference was found. The same applies to access policy resources assigned during login.

The plan states whether existing subscriber sessions keep their policy, are re-evaluated or must end. Roll out by selection for a subset of subscribers where the policy server supports it.

## House abstractions

Most application teams should not need any of the detail above. A composite kind can state the intent and let a platform team choose how to implement it.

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

Use the first implementation whose condition holds and whose kinds the target supports. The plan shows which one was chosen and everything it creates. Keep the same choice on later plans until someone asks to change it, so that adding one more host doesn't replace a policy with an iRule. Changing implementation is a planned replacement.

## Adding a new policy type

Answer these questions to write a pack for something not covered here.

1. What are its objects, and which are parts of another?
2. Which choices, maps and references describe it? Which field sets the order?
3. What can attach to it, and can something outside BIG-IP select it?
4. When does a change take effect, and what happens to existing sessions?
5. Which content changes without a release, and who owns it?
6. What can a release control, and what is its inverse?
7. Which form can be supported first: existing, document or structured?

If the answers don't fit the available shapes, extend the shapes in a general way. Don't add a rule to the core for one module.
