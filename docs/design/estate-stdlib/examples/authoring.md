# Portable authoring and the second application test

[Design index](../README.md) · [Definition documents](portable-roots.yaml) · [Assignments, inventory and claims](portable-assignments.yaml) · [Review of draft 1](../critique.md)

These examples describe SDK deployments plus the additional rollout checks a controller can choose. The SDK exposes dependent steps after [successful deployment](../planning.md#deployment-success-and-handover). The controller owns any service test, maintenance hold or decision to delay DNS.

Use the same model for a small pair and the [complete Shop matrix](README.md). An application asks for a service, shared content and evidence. The platform selects supported methods, translates business selectors and supplies the operating limits under which it can deliver that service.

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

Each assignment pins `branch-pair@1`. Pin the resolved policy, evidence and binding revisions in the candidate. A replacement member needs a new snapshot and proofs. A changed role contract needs a new estate revision and a deliberate assignment revision. The observed traffic owner and proposed writer may differ. Check the actual writer and sync direction before committing. A single sync group is a **delivery unit** across its owners. Inspect the complete pending group delta and refuse a sync that would accidentally release unrelated work. Coordinate a combined approval or isolate pending changes first.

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

## Shop binding decisions

For a concrete example find `shop-global` at revision 9 in [the assignment set](assignment.yaml). Resolve `global@19`, `commerce/shop@3` and the two [Shop mandates](mandates.yaml). Use `baseline-global` for member readiness. Resolve `release-shop-waf-global`, `release-http-global`, `release-request-id-global` and `release-origin-trust-global` once per selected web authority. The installed definitions specify capabilities, never the number or identity of placements.

Read `global-inventory@17` and the separately identified `shop-global-claims@8` in [placements](placements.yaml). Join each selected authority to its members and check the estate role's writer rule against current evidence. A failed joining condition names both records and the stale or missing key. If a replacement member changes only the population, all of the above definitions and assignments retain their revisions. If a provider binding changes, check its authority and any existing effects before making another request.

| Design choice | Effective contract |
|---|---|
| Client address | Declare `preserve`, `forward` or `not-needed` and the required observation points. Check WAF, logging and policy requirements together. Shop specifies `not-needed` at the application layer. The global T1 SNAT path qualifies only when no downstream rule requires the real client address. If required, refuse it or use a qualified preserving path such as the [routed variant](four-tier.md). A TLS-pass-through T1 cannot insert a trusted HTTP header |
| Balancing and persistence | Specify per-pool and DNS settings. Shop uses round-robin LTM, no session persistence and a round-robin eligible-site public DNS policy with a 120-second TTL. Private records have a 60-second TTL. Account for the previous TTL as well as current clients at withdrawal |
| Literal origins | Resolve `site-default` to `east-default` or `west-default` in each placement. The same text at two sites cannot prove equivalent reachability. Refuse an unmapped literal |
| Virtual address and self IP | Project each floating slot to an owned or borrowed `ltm/virtual-address` with its traffic group. Retain the slot while either port uses it. Account for every self IP in the same allocator domain and verify [self-IP service policy](https://docs.f5.com/cli/tmsh-reference/17.0.0/modules/net/net_self/) before sharing an attachment |
| Handoff source restriction | The global estate borrows one platform SNAT pool per site on VLAN 108. Check ownership, exact sources, active traffic group and the effective T2 filter. A changed source invalidates the filter. The four-tier estate uses isolated adjacency instead |
| Private telemetry | For `exact-source-union` match both authorised networks with a qualified source-address list or equivalently checked policy on the internal listener. If the pack can express only one source, produce two disjoint [virtual server](https://docs.f5.com/cli/tmsh-reference/17.0.0/modules/ltm/ltm_virtual/) matches and recompute object counts, claims and probes. Never broaden the source prefix |
| Backend ownership | Use the backend's own stable ID for pool and monitor naming. Both routes can use that pool without either listener owning its lifecycle |
| PostgreSQL leader | Revision 3 explicitly declares independent site shards and one fenced writer per site. For one replicated database require exactly one fenced writer **per deployment**. Feed that same writer identity to all sites and prove the remote-private path, source restrictions, return, latency and failover. A read-only replica cannot satisfy writer readiness |
| Probes and external operations | Bind the DNS and issuance operations, database leader identity and device monitor credentials needed to render or deploy. A controller can separately require log delivery and authenticated database and Redis tests under its own grants before activation |

A field that cannot be inferred safely remains unresolved. In particular a public traffic path with unknown client identity needs an explicit acceptance decision. The table counts in the Shop walkthrough describe intended logical listeners under the named assumptions. Physical projections and grants must be recomputed for the chosen carrier.


### One replicated PostgreSQL database

For a deployment with a single writer, publish a different workload revision. Keep both site-local private VIPs, permitted callers, private DNS views, authentication and encrypted client sessions. Replace the backend's cardinality and routing requirements with the following fields.

```yaml
cardinalityScope: per-deployment
dataOwnership: single-fenced-writer
remotePath: verified-private-only
health:
  probe: authenticated-writable-primary
  minimum: 1
  maximum: 1
  credential: {source: probes, use: postgres-readiness}
  require: fenced-writer
```

Read one membership and fencing epoch for the entire deployment. If East is primary, project `10.42.3.11:5432` at both private pairs. The West pool must use the East network space and prove the remote-private path, effective translated caller, private routing in both directions, latency limit and source permissions. The supplied West prefixes permit only local private egress. This alternative therefore **holds** until the estate and external network owner qualify a cross-site path. It cannot fall back to a public address or a local read replica. On promotion invalidate the old epoch at both sites and re-evaluate continuity and all affected routes before exposing the new writer.
