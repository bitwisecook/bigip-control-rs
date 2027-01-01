# Proposed input documents

[Design index](../README.md) · [Walkthrough and expected renders](../shop.md) · [Device views](device-views.md) · [Provider recipes](provider-recipes.md)

These are synthetic, reviewable inputs for `estate.design/draft-3`. Each `---` boundary starts another document. The same records could come from programs or independent stores. They are design fixtures. They carry no live authorisation.

Start with [Store and Help](authoring.md) for a small pair. For Shop pick a row in the table below and a workload revision. All twelve combinations use this same authoring model. The only other files needed to understand the physical results are the [device views](device-views.md) and [four-tier details](four-tier.md).

| Estate pin | Assignment ID, revisions 4, 5 and 6 bind workloads 1, 2 and 3 | Baseline assignment | Population and claims | Physical members |
|---|---|---|---|---|
| `pair@18` | `shop-pair` | `baseline-pair` | `pair-inventory@17` | 2 |
| `gtm@18` | `shop-gtm` | `baseline-gtm` | `gtm-inventory@17` | 5 |
| `global@18` | `shop-global` | `baseline-global` | `global-inventory@17` | 14 |
| `four-tier@2` | `shop-four-tier` | `baseline-four-tier` | `routed-inventory@24` | 24 |

| File | Meaning |
|---|---|
| [portable-roots.yaml](portable-roots.yaml) | An application-neutral HA estate, a shared policy and two separate application owners |
| [portable-assignments.yaml](portable-assignments.yaml) | Onboarding, security release, Store and Help assignments, followed by separate inventory and claims |
| [workloads.yaml](workloads.yaml) | Three complete revisions of one Shop application. Select one. No inheritance or hidden incremental patch |
| [shared.yaml](shared.yaml) | WAF, HTTP profile, iRule, TLS settings, trust bundle and monitor template |
| [onboarding.yaml](onboarding.yaml) | One portable baseline for all four estates |
| [policy.yaml](policy.yaml) | Two shared typed values imported by the estates. Common provider and operating policy plus the delivery and proof policy |
| [estates.yaml](estates.yaml) | Pair, site with GTM and two-site global. Each supplies selectors, roles, paths, placement and publication rules |
| [four-tier.yaml](four-tier.yaml) | Additional two-site estate design using the same Shop definition. T3 alone supplies backend SNAT |
| [four-tier-snapshot.yaml](four-tier-snapshot.yaml) | Independently versioned observation set and example claims for the [routed estate](four-tier.md). Includes a spare T2 per site and four static T3 pairs |
| [placements.yaml](placements.yaml) | Independent member and authority snapshots plus placement responses for the first three estates |
| [mandates.yaml](mandates.yaml) | Scoped example restrictions, application names, EC2 selectors, key custody, challenges and probe grants resolved by policy reference |
| [observations.yaml](observations.yaml) | Compact synthetic inventory and provider results. Only the sites selected by the estate enter a run |
| [assignment.yaml](assignment.yaml) | 32 assignments in four groups. Each group has one baseline, four independently owned installed releases and three alternative Shop revisions |

## Resolve one selection

1. Select one Shop assignment revision. The four estates are alternative deployments. Never deploy all of them against the same DNS name. Each Shop ID retains its owner and incarnation across revisions within its estate.
2. Resolve the estate, workload, installed and value imports by exact pin. Select the matching `baseline-<estate>` and the required `release-<resource>-<estate>` assignments. Workload revisions 1 and 2 require the HTTP profile and WAF. Workload revision 3 also needs the iRule and trust bundle. Unused assignments grant no authority to deploy. The TLS value and health template create no separate installation.
3. Resolve `policyRefs` under the authenticated owner. Combine the policy's `purposes`, estate `bindings` and the assignment's delegated `purposeMap`. `device-inventory` selects the estate's inventory source. `siteDefaults` supplies fixed interface addresses. The inactive `interface-address` purpose has no writer registration. A managed interface would activate the conditional requirement for a qualified allocator instead.
4. Join the population to `shop-inventory@17` by site. Each `hostOctet` selects the fixed host part of every attached /24 on tagged port 1.1. Management uses its own path. `site-default` resolves to that site's `siteSpace` and route domain. Separate public and private IPAM scopes map into it. Verify the actual network edges before accepting reachability.
5. The supplied claim sets illustrate assignment revision 6, which selects workload revision 3. For assignment revisions 4 and 5 request new claims for the same eligible web and publication roles. The fixture assumes the same web choices. Leave private capacity unused unless its authority also serves web. A different assignment digest, placement epoch or set of eligible units needs its own proof. Never replay the revision 3 receipt against another selection.
6. Apply the EC2 mapping in the services mandate to the site's account, region and VPC and match the common state, application tag and each row's component tag. The service directory supplies private addresses. The workload supplies destination ports. `heldExample` and `issuedExample` illustrate preparation results. They establish no prior ownership.
7. Project only the selected site VIPs into public DNS. The private zones and the ACME challenge each require independent rights. Verify delegation, prior contents and reachability before activation.

## Deployment policy for the Shop examples

Each estate imports `platform/service-delivery@2` from [the policy library](policy.yaml) and selects its rules in `spec.dependencies`. The host supplies the referenced inputs and grants. There is no separate list of deployment steps for Shop. The compiler derives the order from the resolved service relationships. The same workload definition applies on an empty device and on one with verified shared installations.

Match each installed dependency against the producer's authenticated assignment. One matching delivery rule overrides the specified defaults. Reject conflicting matches. An owner mandate of `platform/release@1` permits consideration of on-demand preparation under the owner's separate approval. An unresolved mandate cannot authorise a write. See [installation modes](../shared-releases.md#on-demand-installation).

| Estate | Inputs that determine the order | First upstream dependency |
|---|---|---|
| Pair | The public and private paths both select the web role. The inventory and claims resolve it to one configuration authority | For workload 3 the private services feed web on the same pair. The verified public listener feeds the external DNS owner |
| GTM | Separate private and web authorities, plus a DNS role and an authorised GTM view | The verified site VIP feeds GTM. No intermediate ingress devices appear |
| Global | The public path includes ingress. The handoff rule requires all selected sites. Look up the selected web units, required ports and verified ingress SNAT sources | Every selected handoff must pass before any initial ingress write. Pools contain only same-site endpoints |
| Four-tier | Resolve the additional gateway, ingress adjacency and release group relationships from the selected inventory | Each T2 needs its own verified egress paths. The returned groups determine which T2 checks each ingress must await |

### Same estate, different lookup

Use [four-tier@2](four-tier.yaml), `shop-four-tier@6`, workload `commerce/shop@3` and the [routed inventory and claims](four-tier-snapshot.yaml). The estate author controls the permitted lookup and grouping rule. The inventory owner supplies the actual membership. The caller supplies accepted facts to the planner.

1. Resolve `device-inventory` to `inventory` through the estate bindings. It uses the inventory reader profile in the shared policy. Bind the actual snapshot, site scope, authority and coverage. The approved web selection has two units per site. The third is a spare.
2. The snapshot reader exposes `sites[site].ingressAdjacencies` as `ingress-adjacency` edges and `gatewayOrder[authority]` as ranked `gateway-order` edges. Check each declared ingress member and both distinct gateway pairs on the selected transit. Preserve priority. A missing fallback cannot be converted into a direct route.
3. Read `sites[site].releaseGroup` as exactly one `release-group` relation per selected site. The canonical group key includes the source authority and scope. The fixture returns `public-ring` for both sites. The initial barrier covers both sites, while each pool remains local.
4. Workload 3 has HTTPS and a redirect. Calculate the expected set from the selected targets and applicable listener ports. Two sites with two targets each and two ports require eight proofs. Workload 1 needs only four. Private ports never join the public handoff.
5. The public publication policy independently requires all selected sites. Even when a site may install its ingress earlier, neither public DNS writer can publish an incomplete answer set. Direct or cached client access remains subject to its own exposure gate.

Assume East has four valid proofs and West lacks HTTPS on its second target. Compare three separate planning inputs. Each changed answer requires its own snapshot and validated placement. No row mutates a running plan.

| Lookup answer | East ingress | West ingress | Public DNS |
|---|---|---|---|
| Both sites → `public-ring` | Hold at 7 of 8 | Hold at 7 of 8 | Hold |
| East → `ring-a`, West → `ring-b`, both independently authorised | Eligible for restricted installation at 4 of 4, subject to all other gates | Hold at 3 of 4 | Hold for both VIPs |
| East → `ring-a`, West missing or ambiguous | Membership incomplete. West might belong to East's group | Membership incomplete | Hold. No singleton fallback |

This comparison changes only the relationship input. The [full failed-proof rehearsal](../shop.md#one-missing-proof) uses the first row. If topology changes after approval, refresh and replan the affected stages. Never reuse an earlier permit just because a new group would make the check easier.

## Join physical address occupancy

The [site snapshot](observations.yaml) defines the conflict key after translating each allocator space to the observed physical network. In these examples East and West have distinct `siteSpace` values. Within a site, every authority using the same routed space participates, including externally owned devices. A different tenant, inventory provider, prefix record or VIP purpose does not create an independent address.

For `gtm` East, expand `east-edge-a/b` on VLAN 109 first. Their fixed self IPs `10.42.9.11` and `10.42.9.12` intersect the private VIP range `.10–.19` even though the services pair owns the VIP. Exclude both from allocation. The services pair uses `.31` and `.32` outside the range. With no other reservations, eight candidates remain before holding `.10`. In the routed placement no edge member uses VLAN 109, so those two exclusions cannot be copied across estates. Query and recheck all actual owners under the allocation guard, including the separately owned SNAT pool where applicable. Partial coverage cannot prove a free address.

## External evidence

- The log sender is a platform exporter in the permitted `shop-edge` subnet. The estate is responsible for a verified BIG-IP log delivery path to it. Its TLS connection to the collectors traverses the private logging VIP even if the public and private VIPs share one pair. This avoids assuming that an appliance can send to its own VIP. Exclude the logging listener from the access-log source to avoid recursion.
- The examples specify desired application behaviour for cache failure and telemetry. Evidence for that behaviour comes from the application owner. They do not configure application processes or database replication.
- The policy uses logical profile names for access, module levels, cipher policy, saves and artefacts. A host must provide concrete grants, supported build facts, approved content digests, device identities, revisions and observations before admission. No secrets, real account access, active policies, signed approvals or provider receipts are included.
