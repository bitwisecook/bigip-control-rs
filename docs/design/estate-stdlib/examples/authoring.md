# Portable authoring and the second application test

[Design index](../README.md) · [Definition documents](portable-roots.yaml) · [Assignments, inventory and claims](portable-assignments.yaml) · [Review of draft 1](../critique.md)

Use these examples as the proposed authoring boundary. The original Shop examples remain a comparison baseline with expanded provider requirements and inline site data. A host importing them needs the normalisation described below. The goal is to preserve application behaviour without making an application team manage allocator protocols or a platform owner enumerate every application's listeners.

## One assignment type

The [definitions](portable-roots.yaml) give a platform a public HTTPS class and a pair selected by scope. One shared policy requires enforcement. It has no target role. An existing [onboarding definition](onboarding.yaml) supplies the platform requirements. Store and Help have different listener keys, hostnames, owners and origin sources. The estate refers to none of those keys.

The [binding inputs](portable-assignments.yaml) have six documents. Four use the same assignment shape. One is inventory, one is a synthetic ledger result. Both have independent revisions. They can come from independent stores.

| Assignment | Resolution | Example outcome |
|---|---|---|
| `branch-baseline` | Platform owner selects all physical members of the edge role | Verify both members, their actual grouping, trust, self addresses, clock and eligibility |
| `branch-protection` | Security owner selects one installation per edge authority | Verify the current projection 14 of definition 1, plus both peers |
| `branch-store` | Commerce requests public-web. Its grant covers only `store.example.com` | Public address `203.0.113.40`. Derive a monitor from `platform/health@2` with `/readyz`. Borrow projection 14 |
| `branch-help` | Support requests the same exposure class under its own name grant | Separate `203.0.113.41`, a literal origin with explicit space and a second edge to projection 14 |

Each authority and provider reference is illustrative. The host resolves scoped policies, bootstrap grants, site defaults and clients from the registry. `web-profile@1` binds approved HTTP and TLS settings, a credential custodian, ACME account, DNS-01 challenge authority and compatible native mechanism. The two zone grants authorise different records. They confer no blanket zone permission. The reference setup assumes both consumers were already allowed by the security owner. A new unauthorised team would require an explicit grant.

Select compatible estate revisions under the assignment's version rule. In this example `1.x` admits the initial version and compatible updates in major 1. Pin exact estate, policy, evidence and binding revisions in the candidate. A resolved choice cannot float during replay. The observed traffic owner and proposed writer may differ. Check the actual writer and sync direction before committing. A single sync group is a **delivery unit** across its owners. Inspect the complete pending group delta and refuse a sync that would accidentally release unrelated work. Coordinate a combined approval or isolate pending changes first.

### Derive operations and check grants

| Requirement | Compiler expands | Refuse when |
|---|---|---|
| Ensure an address | Resolve the slot, inspect prior work, reuse an allocation or reserve with durable exclusion. Add renewal or commit only if its actual lifecycle requires them | A lookup-only source cannot establish a needed new right |
| Public server identity | Select a permitted issuer or acceptable existing identity, custody and any challenge writer, then verification and lifecycle actions | The challenge scope, key grant, supported target or proof is missing |
| Publication | Resolve zone, view, permitted type and TTL, baseline, conditional update, independent observation and retirement | An unrelated owner, overlapping name, prior TTL or missing delegation makes the transition unsafe |
| Probe or monitor | Declare vantage, expected application result, required credential use and qualified mechanism | An authenticated probe has neither a worker grant nor an approved external proof source |
| Shared dependency | Resolve exact definition, projection and attestation, then register the pending edge and verify effective use | A valid name is the only evidence of installation |

Report every implied operation in the preview, including its scope, owner and failure behaviour. Host settings can supply credentials by reference. A compiler cannot grant them to itself. For a qualified permanent allocator the same workload requires no separate provider commit. For a borrowed VIP it requires no reserve or release.

### Change one thing

- Add Help to the existing pair by adding only the Help definition and assignment. Compare the digest of each pre-existing definition, estate and platform policy. They must be unchanged. The new binding, projection edge and actual device delta belong to Help.
- Rebuild `branch-b`. Change only the inventory generation and current facts, then re-qualify the replaced member and re-acquire affected claims. Invalidate the affected material plan. The assignment and workload pins stay valid.
- Use another qualified allocator for future slots. Keep prior operations inspectable under the old provider. An existing slot needs an explicit transfer if the authority changes.
- Remove Store. Release its own address only after withdrawal, old TTL, drain and rollback gates. Help still consumes the policy. Retire independently by authority when each authority's own edges are proved empty.

## Interpreting the original Shop data

Treat the first three estates' rosters, writer names and snapshot references as frozen **observation fixtures**. Extract them before calculating the slow design digest. Expand each `onboarding` block into an assignment for the named target scope and baseline. Convert each shared placement hint into an owner assignment against the matching capable role. Preserve its capability requirement. Move application-specific tenant, purpose, host and zone selections from the common policy to the relevant assignment. Match the public exposure class on each listener. Derive the reachable operations from purpose and disposition. The expanded lists in the historical fixture illustrate a provider choice. They cannot require a redundant commit from a permanently exclusive allocator.

An importer must show these extracted records and compare the resulting managed projection, dependencies and claims before accepting the conversion. Do not silently reinterpret an existing signed revision. Keep both source and normalised records with independent digests. The historical examples are design data, with no automatic migrator supplied.

| Previously implicit choice | Required interpretation for a real candidate |
|---|---|
| Client address | Declare `preserve`, `forward` or `not-needed` and the required observation points. Check WAF, logging and policy requirements together. The original T1 SNAT example is compatible only when no downstream rule requires the real client address. If required, refuse it or use a qualified preserving path such as the [routed variant](four-tier.md). A TLS-pass-through T1 cannot insert a trusted HTTP header |
| Balancing and persistence | Specify per-pool and DNS settings. For a concrete trial use round-robin LTM, no session persistence and an eligible-site DNS policy with a 120-second TTL. Account for the previous TTL as well as current clients at withdrawal |
| Literal origins | Bind literals to an explicit network space in each placement. The same text at two sites cannot prove equivalent reachability. Refuse an unmapped literal |
| Virtual address and self IP | Project each floating slot to an owned or borrowed `ltm/virtual-address` with its traffic group. Retain the slot while either port uses it. Account for every self IP in the same allocator domain and verify [self-IP service policy](https://docs.f5.com/cli/tmsh-reference/17.0.0/modules/net/net_self/) before sharing an attachment |
| Handoff source restriction | On a translated handoff use a platform-owned explicit SNAT pool with verified permitted sources when stable identity matters. Automap is admissible only with proof of the complete effective source set. A changed floating address can invalidate the filter |
| Private telemetry | Match the two authorised networks with a qualified source-address list or equivalently checked policy on the internal listener. If the pack can express only one source, produce two disjoint [virtual server](https://docs.f5.com/cli/tmsh-reference/17.0.0/modules/ltm/ltm_virtual/) matches and recompute object counts, claims and probes. Never broaden the source prefix |
| Backend ownership | Use the backend's own stable ID for pool and monitor naming. Both routes can use that pool without either listener owning its lifecycle |
| PostgreSQL leader | The supplied pair of site-local writers assumes independent site data. For one replicated database require exactly one fenced writer **per deployment**. Feed that same writer identity to all sites and prove the remote-private path, source restrictions, return, latency and failover. A read-only replica cannot satisfy writer readiness |
| Probes and external operations | Declare private DNS, public DNS, certificate validation, log delivery, database leadership and authenticated DB and Redis probes as explicit recipe obligations. Require scoped grants or independently supplied proofs before activation |

A field that cannot be inferred safely remains unresolved. In particular a public traffic path with unknown client identity needs an explicit acceptance decision. The table counts in the Shop walkthrough describe intended logical listeners under the named assumptions. Physical projections and grants must be recomputed for the chosen carrier.
