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
| Protocol security profile | Structured | It is a set of settings for one protocol. |
| iRule | Code | It is source text with references to other objects. |
| Data group | Table | It is often shared, large or updated outside releases. |

## Select the policy representation before planning

A module pack identifies fields, parts and references in a policy. The adaptor codec reads or writes the native policy form. Use the application schema to choose whether intent owns structured content, a document, code or a table.

<a id="policy-content-flow-diagram"></a>

<!-- diagram: linked projection-flow -->

![A native reply and catalogue definitions enter the object model. The binding projects a typed view.](../guides/projection-flow.svg)

[Choose a content form](application-schema.md#content-forms) · [Inspect a native REST route](../../bindings/python/docs/reference/adaptor/rest.md#inspect-a-catalogued-route) · [Diagram source](../guides/projection-flow.dot)

## From the catalogue to the device

Each module keeps its policies in its own way, but every policy has the same five parts: a container, parts inside it, variants of each part, links to other objects, and a cycle from the stored policy to the one in effect. The catalogue describes these parts as data. The bindings and the adaptor are generated from them, so a new policy type is new records, not new code.

| | LTM policy | Access policy | WAF policy | Firewall and NAT policy | Protocol security |
|---|---|---|---|---|---|
| Container | `ltm/policy` | Access profile, access policy | `asm/policy` | `security/firewall/policy`, `security/nat/policy` | Security profile for FTP or SMTP |
| Parts | Rules, each with conditions and actions | Items, each with agents and branches | Entities, such as URLs, parameters and signatures | Rules | The settings of each protocol |
| Identity and order | Name; order from `ordinal` | Name; a graph through the branches | Name or an ID that the service gives | Name; order from placement | Fixed |
| Variants | The type of each condition and action | The type of each agent | The type of each entity | A rule that matches, or a rule that uses a rule list | The protocol |
| Links | Pools, SNAT pools, virtual servers, data groups, WAF policies, DoS and bot defense profiles | AAA servers, customization groups, resources, the items of the next step | Its parent policy and shared sets | Address, port and rule lists, schedules, translations | Kept by the WAF service, not in the configuration |
| Stored and in effect | A draft object, then a publish | A stored revision, then an apply | A stored revision, then an apply | A commit, then the device compiles and deploys | Stored and applied in one step |
| Attached by | `policies` of a virtual server | A profile of a virtual server, and its per-request policy | An action of an LTM policy | The enforced and staged policies of each context | An FTP or SMTP profile of the virtual server |

### What the catalogue declares

- **Parts.** Each part names its identity and its order rule: a name with a position, a name with an `ordinal`, a placement, or a graph. The order rule tells the codec how to write a change of order. For a firewall rule it is a placement, and never a partial list in REST.
- **Variants.** A variant has a discriminator and the fields of each variant. For an LTM policy action, the discriminator is the action type, such as `forward` or `asm`. For an access policy agent, it is the `type` field. The device keeps the type of an agent also in the header of the agent object, so the catalogue maps both to one value.
- **Fields that the device derives.** An action of type `asm` adds `asm` to the `controls` of the policy. The catalogue declares this, so the planner writes the derived value too, and the readback shows no difference.
- **Links.** Each link names its field path, at any depth inside parts and variants, and its target, as the next section says.
- **Requirements of an attachment.** A policy that `requires` HTTP needs an HTTP profile on each virtual server that uses it. The catalogue declares the requirement, and `validate` checks it against the virtual servers.
- **The cycle.** Each policy type has a [cycle record](layers.md#what-the-catalogue-declares) with its owner, members, markers and apply.
- **Each phase of the cycle.** A cycle has one or more phases: a store, a publish, an apply, a compile, a deploy. Each phase has its own record: who can run it, what it reads, what it writes, what it puts in effect and where, whether a second run is safe, and an optional verifier with a version. Thus one schema holds the shapes that the lab showed: a compile and a deploy for the whole device, a publish of a draft that is a separate object, and an apply that takes every pending change. A future type that fits none of them extends the schema. The lab results prove these shapes, not that every future cycle fits them.

### Links

The graph work for this page found these shapes of a link. The catalogue declares each link with one of them.

| Shape | Example |
|---|---|
| One name in a field | `access-policy` of an access profile; `fw-enforced-policy` of a virtual server |
| A list of names | `policies` of a virtual server |
| The keys of a block | `profiles` of a virtual server; `items` of an access policy |
| The keys of a block, with the kind in a field of each entry | `agents` of a policy item, where `type` gives the agent kind |
| A name inside a part | The address lists of a firewall rule, the next item of a branch |
| A name after a keyword in a variant | `pool` of a forward action; `policy` of an `asm` action, which names a WAF policy, not an LTM policy |
| A family | A profile of a virtual server can be an LTM, access, DoS, bot defense or protocol inspection profile |
| Held outside the configuration | The security profile of an FTP or SMTP profile, kept by the WAF service |

Each link also declares the following:

- **Whether the device protects it.** The device refuses to delete an object while a protected link names it. On 21.1, every link of an LTM policy and a firewall policy that was tested is protected.
- **Whether drafts hold it.** A draft of an LTM policy protects its pools like a published policy. Thus a delete that a plan needs must first change or delete the drafts that name the object, and `used_by` includes drafts.
- **Whether `none` is a value.** `none` names nothing. `automap` in a NAT translation names nothing either.
- **Where the link is read.** For a link held outside the configuration, the catalogue names the driver that reads it. When that driver is not available, `used_by` for the target is marked incomplete.

The object graph of bigip-conf-tree follows the same shapes. Its rules for policies are written by hand now. When the compiled catalogue exists, they are generated from these declarations, and a test compares the two until then.

**What the graph can prove.** The graph reads the text of the configuration. It keeps the boundaries of each token, so a quoted value is one token, and a quoted path with a space is one name. It finds the variant of an action or a condition before it reads its arguments, so the word `pool` in the text of a header value is not a link. Even so, the graph cannot show every user of an object: a node can be missing, a name can be built at run time, a source can be partial, and a name can match more than one object. Each link thus has a coverage: certain, ambiguous or incomplete. Before a delete or a rename uses the reverse links, tests cover quoted names and literal text, two candidates for one name, the branches of an access policy, links that only a draft holds, address lists that policies share, and partitions that the account cannot see.

### In the bindings

The bindings give the parts, variants and links as types of each language.

```python
route = ltm.Policy(
    "route",
    requires=["http"],
    rules=[
        ltm.policy.Rule(
            "api",
            when=[ltm.policy.HttpHost(datagroup=api_hosts)],
            then=[ltm.policy.Forward(pool=api_pool), ltm.policy.AsmEnable(policy=protection)],
        ),
    ],
)
```

- **Variants are closed types.** An enum in Rust, a sealed interface in Java, a tagged union in TypeScript, a set of classes with one base in Python, and an interface with one struct for each variant in Go. Tcl uses a dict with a `type` key. A program cannot build an action with the fields of two types.
- **Links hold objects.** `Forward(pool=api_pool)` holds the pool, so a rename of the pool reaches the policy. A link to a family has the type of its base, and `of` filters it, as [links](shared-catalogue.md#links) say.
- **Reverse links span modules.** `api_pool.used_by` gives the LTM policies, their drafts and the virtual servers. `address_list.used_by` gives the firewall rules and, through them, the contexts that enforce them.
- **Parts keep their order and identity.** `route.rules["api"]` gives a rule by name, and the collection keeps the order of the device.

### In the adaptor

The adaptor helps a program to define a correct policy before any write, and then to put it into effect in the order that the device needs.

**Define and check.**

- `check` checks each variant, each link and each requirement against the catalogue, as [`tx.check()`](api/adaptor.md#public-operations) does. A link must resolve to an object of the right kind in the view or in the draft.
- The planner adds the derived fields, so a draft and a readback agree.
- The preview lists the footprint of a change. A change of a shared object, such as a data group or an address list, reaches every policy that uses it. The preview names those policies and their cycles.
- The switch validates the change on the device just before its commit, as the [transactions](layers.md#the-commit-point-is-a-switch) say.

**Deploy.** The planner orders the steps from the links and the cycle record.

1. Create the objects that the policy links to, such as pools, lists and WAF policies.
2. Store the policy: a draft of an LTM policy, the parts of an access policy, or the rules of a firewall policy.
3. Put the stored policy into effect: publish, apply, or wait for the device to compile and deploy.
4. Read back the version in effect.
5. Attach the policy to its virtual server or context. This is the exposure, and [controls](application-schema.md#controls) can stage it.

A removal is the reverse. The plan detaches the policy, deletes it and its drafts, and then deletes the objects that only it used. A rename of a kind that cannot be renamed becomes a copy, a change of each link to the copy, and a delete.

**Verify.** The readback of each step uses the markers of its cycle. A stored change that is not in effect is not done.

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

The links of the actions and conditions are protected, in a draft as in a published policy. BIG-IP refuses to delete a pool, SNAT pool, virtual server or data group that a rule names, and refuses to delete a policy that a virtual server uses.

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

## Firewall policies

```yaml
edge-firewall:
  kind: security/firewall/policy
  role: edge
  spec:
    rules:
      - id: partners-web
        match:
          protocol: tcp
          source: {address-lists: [{ref: partners}]}
          destination: {ports: [443], port-lists: [{ref: web-ports}]}
        action: accept
        log: true
      - id: baseline
        rule-list: {ref: baseline}
      - id: default
        match: {protocol: any}
        action: drop
```

The same shape serves a rule list, the inline rules of the management port and a NAT policy, whose actions link to translations.

**A rule is a part of its policy.**

- Its name is its identity in the policy.
- Its place in the list is its order. The model has no order number. The device's rule number is read-only.
- BIG-IP has no rename of a rule. A new name is a deletion and an addition, and the rule loses its statistics.
- A rule can carry a UUID, which the catalogue marks as fixed. When the application gives one, the readback and the difference use it, so the plan can still show a change of name.

**A rule matches traffic, or it uses a rule list.**

- The device refuses a rule with a rule list and match criteria. With a rule list, only the status and the schedule of the rule take effect.
- Thus each binding shows a rule as one of two variants. A match rule has criteria, an action, a status, a schedule, logging and an iRule. A list rule has the rule list, a status and a schedule. An invalid mix cannot be written.
- The rules of a rule list are match rules only, because rule lists do not nest.

**Criteria are typed sets.**

- The source and the destination each hold addresses, ports, FQDNs, geographic regions, address lists and port lists. The source can also hold VLANs, zones and user identities.
- Addresses and prefixes are [native values](native-types.md) with their route domain. Ports and ranges are typed values.
- The order inside one criterion has no meaning, so a difference compares sets.

**Shared lists are objects, and a rule links to them.**

- Address lists, port lists, rule lists and schedules are objects of their own. An address list can contain other address lists, and the device refuses a loop.
- The device protects each of these links. It refuses to delete a list that a rule or another list uses, and a policy that a context uses. Thus each link is in the graph, and `check` gives the same answer before the write.
- A rule that names a different list changes only the link of that rule. It never changes the content of the shared list. A change of the list is a separate edit of the list, and its footprint holds each policy and context that uses it. A set of the full source replaces each criterion; an edit of one criterion keeps the others.
- An address list and a port list each have three tmsh paths. The catalogue gives one kind and lists the [other paths as aliases](shared-catalogue.md#sources).

**Order edits become placements.**

- A draft changes the order with `insert`, `remove` and `move_entry` on `rules`.
- tmsh: the codec writes each change as one placement relative to a neighbour, `place-before` or `place-after` with a rule name, `first` or `last`. Each rule takes at most one placement in a transaction. The device resolves the placements of a transaction at its commit.
- REST: the codec adds a rule with a POST to the rules of the policy, with its placement. It writes the whole list only when the plan replaces it.
- A REST PATCH of the policy with some of its rules deletes the others. The codec never sends one.

**Contexts and their order.**

- Enforced and staged policies attach to the global rules, a route domain, a virtual server and a self IP. One policy can be enforced and staged on the same context.
- The device evaluates the global rules first, then the route domain, then the virtual server or the self IP. An `accept-decisively` match ends the evaluation of the later contexts.
- A read-only view of a listener gives the rules of every context that applies to it, in this order. Thus a person can review the full chain for one application.

**Releases.**

- A move from staged to enforced is a [mode control](application-schema.md#controls). The release changes the attachment, not the policy, and a move to the weaker mode needs its approval.
- A firewall policy has no native move. `copy-from` makes a native copy, so a rename is a copy, a repoint of each context and a deletion.
- A stored change does not prove that the device enforces it. The device compiles and deploys the rules after the commit, as [apply cycles](layers.md#apply-cycles) say. A change of a shared list changes every policy that uses it, so its footprint includes those policies and their contexts.
- An enforced and a staged attachment are two different dependencies, each with its own rules of exposure. A policy that is not attached can have no compiled result yet.

**What the code does.** A program can change the address lists in the source of a rule that exists, through REST and tmsh. The plan has two units: the fenced change of the rule, and the apply of the firewall.

- In automatic mode, the apply waits until the firewall is `quiescent`. In on-demand mode, it starts the compile, and then the deploy, when each one waits for a `run`.
- The preview refuses the edit when another change waits for the compiler.
- A `run` whose reply was lost never goes again. When the rules are in effect later, the outcome is `Satisfied`, because another writer can start the same phase. When the device already waits for the deploy, a new attempt starts the deploy.
- A compile that fails gives `Refused`, and the change stays stored.
- No route adds, removes or moves a rule yet. No capability record exists, so `qualify` refuses each edit until the lab proves it. The names in the replies are those of 21.1.0.4 (LAB-84).
- BIG-IP refuses a `run` when nothing waits for it. If another writer started the phase first, the apply waits for that run and the outcome is `Satisfied`.

**What the lab proved.** The lab tested the automatic and the on-demand compile and deploy on the LTM contexts that it used, and the effect of a change to a shared list. These stay unproven: the global and route domain contexts, the effects of a NAT policy, principals with fewer rights, recovery from a failed compile, and synchronisation. The capability records say so until a lab test proves each one.

## Protocol security

Two features carry this name.

- **Security profiles for FTP and SMTP.** An FTP or SMTP profile of the virtual server enables protocol security. The WAF service keeps the security profile and the link to it, so they are not in the configuration and have no REST route. The WAF driver reaches them over the shell, through the local interface of the service. The catalogue gives these kinds in its WAF part, and the link from the LTM profile is held outside the configuration.
  - In the Configuration utility, one action of the user stored and applied the change. The lab has not proved where the local interface of the service puts a change in effect, or which transport can carry it. Until it does, the capability record of the operation says that its activation boundary is not known.
- **Protocol inspection profiles.** These are configuration objects. A virtual server attaches one in its `profiles`, so the link is a member of the profile family. Its checks and signatures are built-in objects that the catalogue lists by version.

The adaptor gives both features the same interface as other policies: a typed profile with its settings, a link from the virtual server, and a cycle record.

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

**Comparison.** A device removes the blank lines and the spaces at the ends of the source. So a comparison leaves out the whitespace at both ends, and a write sends the source as you gave it. All other text compares exactly, with its line ends. Without this rule, a source with a blank first line is different after each write.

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
- **Internal or external.** An external data group takes its file only at creation (LAB-94). So a change of the content is a new file, a new data group that names it, and then a change of the iRule to the new group. The old group and file stay for the way back. tmsh and mcpd refuse another file for a group that exists, and REST answers 200 but keeps the old one, so the preview refuses this change. A delete and a create of the same group in one tmsh transaction can leave a group that nobody can read, so no plan has that form. A change between internal and external is a replacement, because they are different kinds.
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
