# Critique of the estate standard library design

[Design index](README.md) · [Interfaces](interfaces.md) · [Planning](planning.md) · [Library](library.md)

Review of commit `789d3e2a`, 1 January 2027.

## Verdict

**The ideas are a sound basis. The interfaces are not ready to build on.** The safety model is strong. The separation of concerns breaks in the design’s own example files, the interface set is too large and repeats itself, and the main feedback example uses the wrong mechanism.

Six changes matter most, in this order:

1. Give every root an assignment, and take application names out of the estate policy and role names out of the shared definitions.
2. Split the estate into slow policy and fast inventory. Today one revision holds both, so a device swap re-pins every application.
3. Replace 96 operations with four interface shapes, and let an author return a small result that the SDK wraps.
4. Settle on one allocation contract. This design must not add another.
5. Give the user’s agents a complete handover: what must stay true, and a valid request for removing failed capacity.
6. Write stock providers once in Rust and offer them in every language. Keep native code for the customer’s own functions.

**Keep these as they are:**

- One authority for each fact, with the deployment store holding relationships only.
- Four outcomes that stay apart: found, proved absent, partial and unknown.
- The two-session test, and inspecting a lost reply instead of sending it again.
- Borrowing a shared object without owning it.
- No daemon in the SDK. The user’s agents own time and ongoing maintenance.
- Names assigned after placement, from a stable identity.

## Separation of concerns

The rule in [definitions.md](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/definitions.md?plain=1#L7) is right: a definition says what, an assignment says where, and the estate gives it meaning. The example files break that rule in four places.

```mermaid
flowchart TB
  A["<b>Assignment</b><br/>Says where<br/>Only the workload has one"]
  W["<b>Workload</b><br/>What the application needs<br/>Owner: the application team"]
  S["<b>Shared definition</b><br/>What others can use<br/>Owner: security or platform"]
  P["<b>Estate policy</b><br/>Rules for every application<br/>Owner: the platform team"]
  E["<b>Estate, one revision</b><br/>Roles and topology: slow<br/>Roster, writer, snapshot: fast"]
  A --> W
  A --> E
  W -. "reserve, commit<br/>letsencrypt" .-> P
  P -. "web, redirect<br/>shop.example.com" .-> W
  S -. "placement: role web" .-> E
```

A dashed line is a name that belongs to the other side. A solid line is a pin that belongs there.

### The estate policy knows one application

`platform/estate-policy@5` belongs to the platform team, and all three estates import it. It contains `allowedPublic: [web, redirect]`, which are Shop’s own listener keys. It also contains `publicName: shop.example.com`, the tenant `commerce`, and the purposes `shop-tls` and `commerce-production` ([policy.yaml](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/examples/policy.yaml?plain=1#L64)). A second application needs a new policy revision, then three new estate revisions, then a new pin for Shop.

**Fix.** The policy speaks in classes, such as “exposure class public-web may publish in zones granted to the tenant”. The listener declares its class. The tenant, the zone grant and the purpose map for one application go in its assignment.

### Only the workload has an assignment

The three kinds of root are placed in three ways. The workload has [assignment.yaml](examples/assignment.yaml). Onboarding is placed by a block inside each estate. Shared releases place themselves with `placement: {role: web}`, so a portable definition depends on a role name of one estate. The examples’ README says that shared exports have their own assignments, but none is shown.

**Fix.** Use one `Assignment` type for all three kinds. Remove `placement.role` from shared definitions and keep `requires: [waf.enforce]`. Move `onboarding` out of the estate body. Then “one planning model” is true in the data, and a planner has one loop over assignments.

### One estate revision holds slow policy and fast facts

`gtm@17` contains the topology, the device roster, a fixed `writer` and `snapshot: shop-inventory@17`. The assignment pins `gtm@17`. A replaced appliance or a new writer therefore makes a new estate revision, and every assignment in the estate must move its pin. The estate body can also contain assignments, and each assignment pins its estate, which is a circular pin.

**Fix.** Use three records: the estate (roles, policy, routing), the inventory snapshot, and the bindings. An assignment names an estate and a compatible range. Only the *plan* pins exact digests of all three. The writer is a rule in the estate and a fact in the snapshot.

### The workload knows the providers’ protocol

Every Shop revision lists `lookup, availability, reserve, inspect, commit, release` for its address. It already says `disposition: ensure`, which implies all six. The list does harm too: [reservations.md](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/reservations.md?plain=1#L44) permits an allocator without a native commit, and [provider-api.md](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/provider-api.md?plain=1#L50) leaves commit out of the minimum allocator. Shop would refuse both.

Revision 3 also names `letsencrypt`, DNS-01, the challenge zone and the key custodian. Those are estate choices. The workload needs “a publicly trusted server certificate for shop.example.com”.

**Fix.** A requirement is a contract, a purpose and a disposition. The compiler derives the operations and shows them in the plan.

The reverse also happens. Shop publishes DNS records, and its database and cache probes must authenticate, but revision 3 declares no requirement for the DNS writers or for probe credentials. The examples’ README leaves publication to a recipe. The compiler cannot check “the complete reachable operation set” if these effects are not declared.

## Interfaces

The [operation inventory](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/interfaces.md?plain=1#L87) lists 96 operations, and most of them are the same few shapes with different nouns. A clean set is small in shapes and rich in typed values.

### Four shapes cover almost all of it

| Shape | Covers in the draft | What it always has |
| --- | --- | --- |
| `Read<Q, T>` | Sites, devices, endpoints, DNS answers, vendor objects, definitions, time | Coverage, revision, validity |
| `Hold<S, V>` | Addresses, service IDs, keys, certificates, leases, capacity units | A stable slot, ensure, inspect, release |
| `Change<K, D>` | DNS records, aliases, relationships, CMDB projections, catalogue publication | An expected revision, apply, inspect |
| `Rule<I, O>` | Names, ranking, composition, diffs, joins | Pure and recorded |

`identity.ensure`, `capacity.reserve`, `keys.prepare` and `certificates.order` are one interface. Each takes a stable slot, may finish later, must survive a lost reply, and returns something with an owner and a lifetime. The draft gives each its own verbs and states, so every customer and every binding learns the lost-reply rules four times.

```rust
pub trait Read<Q, T> {
    fn read(&self, call: &Call, query: &Q) -> Result<Reading<T>, Problem>;
}

pub struct Reading<T> {
    pub items: Vec<T>,
    pub coverage: Coverage, // Default: Partial, so silence never proves absence
    pub revision: Option<String>,
    pub valid_until: Option<u64>,
}

pub trait Hold<S, V> {
    fn ensure(&self, call: &Call, op: &OperationId, slot: &Slot, spec: &S) -> Result<Held<V>, Problem>;
    fn inspect(&self, call: &Call, op: &OperationId) -> Result<Held<V>, Problem>;
    fn release(&self, call: &Call, op: &OperationId, held: &Held<V>, proof: &Proof) -> Result<Held<V>, Problem>;
}
```

Renewal and a separate commit are optional traits, for providers that have them. Anything that fits none of the four shapes, such as inventory publication, belongs to the host and can leave this library.

### “One function” is really a page of envelope

The promise in provider-api.md is the right one: a team supplies one function. But the full `Answer` has 6 fields, `Evidence` has 12, `EndpointSet` has 5 and each `Endpoint` has 13. The author of an endpoint reader returns an EndpointSet, but the draft does not say who fills in the envelope around it. Coverage, revision and validity appear in both `Evidence` and `EndpointSet`, although [records.md](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/records.md?plain=1#L5) says they need not be duplicated. If the two disagree, nothing says which one wins.

**Fix.** The author returns a `Reading`. The registry adds the question ID, digest, binding, scope, producer and observation time. The draft also contains no host-language code at all. One 20-line provider in Rust and one in Python would test this page better than more prose.

### The allocation contract must not become one of several

| | SDK today | This draft |
| --- | --- | --- |
| Where | [`allocation.rs`](../../../crates/execution/src/allocation.rs) | `std/capacity` |
| Operations | candidates, reserve, inspect, renew, commit, release | lookup, availability, candidates, propose, reserve, renew, commit, release, inspect |
| Identity of a need | Proposal ID | Slot |
| Retry key | Operation ID | Operation ID |
| Write authority | Epoch | Epoch and permit |

The draft maps its terms to the SDK trait, but it keeps its own operations and states. A host such as Control Offsite also has its own allocation interface to fit.

**Fix.** Make `Hold<AddressSpec, IpAddr>` the SDK trait, generalised from an IP address to any value. Key it by owner and slot. Then move the host to it.

### Guarantees are claims by the provider

A provider declares its own `complete-for-requested-scope`, `exclusive-space` and `inspect-by-key`, and the planner removes pool members on the strength of the first. A customer’s first directory reader can easily forget the ACL case and say “complete”.

**Fix.** Default coverage to partial. Let a binding carry the result of its conformance run, and let the estate require it. The draft already holds on too many removals. Make that limit a required setting that no claim of completeness can lift.

### What a version belongs to

`OperationType` versions each verb (`std/endpoints.resolve@1`), while every example requires a family (`std/endpoints@1`). Version the family. It matches a trait, a package and a conformance suite.

## Feedback and planning

Splitting feedback into evidence dependencies and material dependencies is the best idea in [planning.md](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/planning.md?plain=1#L88). The main example is filed under the wrong one, and the handover to the user’s agents needs more detail.

| Kind | Question it answers | Approval |
| --- | --- | --- |
| Evidence | Is the thing I planned for there yet? | The first approval holds |
| Material | What is the value? | A new child plan |
| **Maintenance condition (to hand over)** | What must the agents keep true after this plan? | The agents’ own policy decides |

### The T2 to T1 example is evidence, not material

The draft treats the T1 pool members as unknown until T2 reports them, and asks for a child plan. But the T2 listeners sit on self IPs that the estate already fixes, such as `10.42.8.21` and `.22`. Once the T2 selection is sealed, every T1 member is known before the first T2 write. Only the proof that T2 serves is missing.

**Fix.** Seal the selection, then plan T2 and T1 together. T1 waits behind an evidence gate. That removes one preview and one approval for each site and port. Keep child plans for values that really are unknown, such as “next free address” or an issued certificate.

### The design hands over to the right place

The user’s agents and workers own everything that happens after a plan: watching, retrying, renewing and reacting. Control Offsite is one example. The library is right to have no loop of its own. What it owes those agents is a complete handover.

Much of that is already in [HostResult](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/review.md?plain=1#L29). It returns the dependency predicates to watch, the evidence expiries, a suggested wake time, outstanding attempts and protected resources. The [event sequence](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/review.md?plain=1#L40) also covers stale and repeated events well. Five things are missing or unclear.

### An agent is not told what must stay true

An agent learns which inputs the plan used and when evidence expires. It does not learn which served conditions the result still relies on, what each one protects, or what to do when one fails. Each agent author must work that out from the plan.

**Fix.** Return a list of maintenance conditions with the accepted result. Each has a predicate, a place to observe it from, a deadline, the exposure that it protects, and the requests that can answer a failure. For the global Shop, one of them is “`east-l7-1` serves `svc-901` on 443, as seen from East ingress”.

Between two agent runs, only the device can react. The design should say which conditions also have a BIG-IP monitor. The [T1 ingress block](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/examples/device-views.md?plain=1#L87) names none for its pools. A TCP monitor may not be enough there: `service-down-immediate-action` [defaults to none](https://docs.f5.com/cli/tmsh-reference/17.0.0/modules/ltm/ltm_virtual/), so a T2 listener with every origin down can probably still complete a handshake. That inference needs a lab test.

### An agent can see a failure and have no valid request to make

The global estate has two T2 units for each site, needs two (`minimumHandoff: 2`), requires `allSlots: true`, and sets `onIncomplete: hold`. When one unit dies there is no third to replace it. The agent notices, but the T1 join can only hold, so a plan that removes the dead member is refused too. The draft leaves this to a “separate authorised mitigation” and never defines one.

**Fix.** Split the target from the floor. `minimumHandoff` is one number that does both jobs today. With a target of two and a floor of one, an agent can ask to remove a target that is proved failed. Adding exposure still needs complete proof. The agents decide when to ask, and their policy decides whether to allow it.

### Every agent would write its own approval limits

The host may approve by automated policy, and that is the right owner. But the library gives the policy only an exact digest to accept. Each agent author must then write the same checks over the differences: this pool, members from this selector, inside these prefixes, at most N changes, never below M ready.

**Fix.** Ship those limits as a standard `Rule`. It takes the exact candidate and the user’s limits, and returns a decision with reasons. The approval still binds the exact digest. This is a convenience for agents and does not block the design.

### Some maintenance does not start from a definition

The design has three kinds of root: workload, shared and onboarding. Agents also start work from accepted state. Two common jobs have no clear entry:

- **Take a device out of service.** Onboarding can [replace a unit](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/onboarding.md?plain=1#L29) “after isolating the old one”, but no request does the isolating: cover the capacity, drain the ingress and move the traffic groups.
- **Renew a certificate on fields that no workload owns.** The design reaches a certificate only through a workload or shared definition.

**Fix.** Define a small set of maintenance requests. Each names the accepted binding, the expected generation, the goal and the limits. They use the same planning and proof rules, and need no invented workload.

### The step between observations is too loose

The [planning functions](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/planning.md?plain=1#L15) include `advance`, which returns Progress, Waiting, Settled or Blocked. That is the function that an agent calls most, and the draft gives it one line. HostResult then carries only an optional `suggestedWake`, although [reconciliation.md](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/reconciliation.md?plain=1#L143) already defines four wake conditions.

**Fix.** Make `advance` the main contract for agents. For each observation it returns at most one permitted action, or a wait with one of those wake conditions, or a hold with a typed reason and the evidence that would clear it. Use one set of outcome words for every executor.

### The global Shop probably cannot go live

Each site’s `database` backend must be exactly one *writable* PostgreSQL primary, East on `10.42.3.11` and West on `10.43.3.11`. A failed database fails website readiness, and `eligibleSites: all-selected` needs both sites. With one primary and a replica, West never becomes ready, so nothing is published. It works only with a multi-writer database or two unrelated ones.

**Fix.** Cardinality needs a scope: one per site, or one per deployment. A backend also needs a way to say “reach the primary in the other site”, which becomes a cross-site path in the plan.

## The standard library of real sources

The catalogue chooses the right sources and describes their failure cases well. Two decisions around it need to change.

### Start with a few real readers

Prove the endpoint interface on four different sources before the catalogue grows: DNS, Kubernetes EndpointSlices, AWS target groups and Consul. They disagree on health, paging and coverage, so they test it well. The draft lists target groups as a [later extension](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/library.md?plain=1#L20).

**Fix.** Write those four as the first `Read<EndpointQuery, Endpoint>` providers, in SDK crates that a host can also use. Start from adaptors that a host already has, where they exist. EC2, NetBox and Cloud Map come next.

### Write each stock provider once

[bindings.md](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/bindings.md?plain=1#L7) requires an independent implementation of every stock provider in every language, and says that a wrapper does not count. The stock column holds about 14 external integrations, and there are 13 language targets. That is about 180 implementations. Each needs fixtures, a lost-reply transcript and live qualification, and the set includes ACME clients and key custody in C and Tcl.

The rest of the SDK does the opposite: one Rust core with native bindings. The real need is that a customer can *replace* a provider in their own language, and that does not depend on who wrote the stock one.

|  | Independent in every language | One Rust set, native extension |
| --- | --- | --- |
| Stock providers to maintain | About 180 | About 14 |
| Customer writes their own in any language | Yes | Yes |
| Customer edits stock source in their own language | Yes | Only in Rust |
| A security fix | Up to 13 times | Once |
| Proof that the interface is language-neutral | Strong | One worked provider for each language |

**Recommendation.** Take the second column, and ship one complete native example for each language, such as the service directory reader. This is a decision for the design owner. If independence was a goal in itself, limit it to the readers and keep ACME, allocation and secrets in Rust.

### What the common workload model still lacks

These are everyday settings that a real application needs and the model has no field for:

- **Load balancing method and session persistence**, for LTM pools and for the GTM answer.
- **Public DNS TTL**, which decides how long the old address must stay alive.
- **Client address.** In the pair, the WAF sees the real client. In the global estate, T1 uses SNAT automap and passes TLS through, so T2’s WAF sees only the T1 self addresses, `10.42.8.11` and `.12`. `platform/http@4` also turns X-Forwarded-For off, and the access log has no client field. The same workload and the same policy then protect less, and nothing reports it.

**Fix.** Add `clientAddress: preserve | forward | not-needed` to a listener. A WAF policy that uses source addresses then requires `preserve`, and the planner picks a mechanism or refuses the placement.

## Smaller findings

| Finding | Why it matters | Change |
| --- | --- | --- |
| Independent owners share one sync group | ConfigSync delivers a whole device group, so a Shop sync also carries a half-finished security release. Only onboarding mentions unrelated pending changes | Name the delivery unit in the plan, so that the agents can queue work for each group |
| OTLP allows two source networks | A virtual server’s `source` takes [one address or network](https://docs.f5.com/cli/tmsh-reference/17.0.0/modules/ltm/ltm_virtual/). `10.42.1.0/24` and `10.42.2.0/24` do not merge exactly into one, and no mechanism is named | Name the mechanism. It can change the listener count |
| T2 accepts only `10.42.8.11` and `.12` | Automap [prefers floating self IPs](https://community.f5.com/discussions/technicalforum/snat-automap---floating-ip-choice/250840). Add one to the T1 pair and T2 can refuse all traffic | Use an explicit SNAT pool that the estate owns |
| No port lockdown on self IPs | The T2 listener shares a self IP on port 443. A probe could reach the management interface if lockdown allows it | Put `allow-service` in the onboarding definition |
| Virtual addresses are not in the object map | Web and redirect share one. It carries the traffic group and outlives either listener | Map each address slot to an `ltm/virtual-address` |
| The website pool is named after the listener, `svc-901` | Backends get their own IDs. A pool shared by two listeners takes the name of one of them, which [identity.md](identity.md) forbids for shared objects | Name pools from the backend ID |
| Literal backends have no address space | library.md requires one. In the global estate both sites send traffic to the same `192.0.2.21` | Require a space, or refuse literals in a portable workload |
| `10.42.9.11` and `.12` are excluded by hand | They are self IPs from a different authority than the VIP range. This is the collision that the design warns about | Put self IPs in the same allocator domain |
| `platform/health@2` is never imported | The template form has no working example | Use it in revision 2 |
| Retirement waits for every consumer | In a large fleet, one unreachable device blocks it for ever | Retire for each authority |
| Certificate renewal becomes frequent | Let’s Encrypt moves to [45 days on 16 February 2028](https://letsencrypt.org/2025/12/02/from-90-to-45.html), so the agents will renew about monthly on every T2 | Return the renewal time as a maintenance condition |

## Suggested core and order of work

The draft plans to freeze the schemas first and compile one path second ([integration.md](https://github.com/bitwisecook/bigip-control-rs/blob/789d3e2abdd377812564cce9ca152d3b956658177fee47fa17e5ceac7570a547/docs/design/estate-stdlib/integration.md?plain=1#L108)). Reverse that. Freeze after two different paths work.

1. **Fix the boundaries on paper.** Write one assignment type, split the estate into three records, and add a second application to the examples. If the second application touches a platform file, the boundary is still wrong.
2. **Write the four shapes in Rust.** Move the allocation trait to `Hold` and write the first four endpoint readers on `Read`.
3. **Compile the website on the pair.** Real code, literal backends, a local address range. Compare the result with a native document written by hand.
4. **Replace one reader in Python.** This proves the one-function promise.
5. **Add the global estate.** One plan for T2 and T1, evidence gates and maintenance conditions. Test it with a small example agent that removes a dead T2 unit.
6. **Freeze the schemas**, then add providers and languages.

Turn the 26 acceptance scenarios into test names at step 2. None of them can run today, and the example files have no schema to check them against.

### Tests that would prove the boundaries

- Add a second application. No estate, policy or shared file changes.
- Replace an appliance. No assignment changes.
- Swap the allocator for one without a native commit. No workload changes.
- Delete the BIG-IP pack. Everything before rendering still works. The draft already has this one, and it is a good test.

## What was checked

This critique covers the README and the 26 other files in the folder, at commit `789d3e2a` on `design/estate-standard-library`.

- All 206 relative links and anchors resolve.
- The YAML parses, and every declared purpose reaches a provider in all three estates.
- The counts for the nine combinations in shop.md were checked by hand, and they are consistent.
- The comparisons with existing code come from reading the allocation, estate call, placed plan, naming and classification sources. No SDK tests were run.
- The BIG-IP findings come from F5’s documentation and the files. Nothing ran on a device. The SNAT order comes from an F5 community thread that points to article K7336, which could not be opened.

Sources: [F5 tmsh reference, ltm virtual](https://docs.f5.com/cli/tmsh-reference/17.0.0/modules/ltm/ltm_virtual/) · [F5 community on SNAT automap](https://community.f5.com/discussions/technicalforum/snat-automap---floating-ip-choice/250840) · [Let’s Encrypt on certificate lifetimes](https://letsencrypt.org/2025/12/02/from-90-to-45.html)
