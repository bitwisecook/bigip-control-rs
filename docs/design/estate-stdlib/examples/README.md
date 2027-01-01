# Proposed input documents

[Design index](../README.md) · [Walkthrough and expected renders](../shop.md) · [Device views](device-views.md) · [Provider recipes](provider-recipes.md)

Use the [shape oracle](../implementation/conformance.md#shape-oracle) for all twelve selections and the [pair trace](../implementation/driver.md#one-pair-from-an-empty-start) for a complete in-process deployment. Match the effective behaviour of every required member and relationship under [CARS](../cars.md).

These are synthetic, reviewable inputs for `estate.design/draft-3`. Each `---` boundary starts another document. The same records could come from programs or independent stores. They are design fixtures. They carry no live authorisation.

Start with [Store and Help](authoring.md) for a small pair. For Shop pick a row in the table below and a workload revision. All twelve combinations use this same authoring model. The only other files needed to understand the physical results are the [device views](device-views.md) and [four-tier details](four-tier.md).

| Estate pin | Assignment ID, revisions 7, 8 and 9 bind workloads 1, 2 and 3 | Baseline assignment | Population and claims | Physical members |
|---|---|---|---|---|
| `pair@19` | `shop-pair` | `baseline-pair` | `pair-inventory@17` | 2 |
| `gtm@19` | `shop-gtm` | `baseline-gtm` | `gtm-inventory@17` | 5 |
| `global@19` | `shop-global` | `baseline-global` | `global-inventory@17` | 14 |
| `four-tier@3` | `shop-four-tier` | `baseline-four-tier` | `routed-inventory@24` | 24 |

| File | Meaning |
|---|---|
| [portable-roots.yaml](portable-roots.yaml) | An application-neutral HA estate, a shared policy and two separate application owners |
| [portable-assignments.yaml](portable-assignments.yaml) | Onboarding, security release, Store and Help assignments, followed by separate inventory and claims |
| [workloads.yaml](workloads.yaml) | Three complete revisions of one Shop application. Select one. No inheritance or hidden incremental patch |
| [shared.yaml](shared.yaml) | WAF, HTTP profile, iRule, TLS settings, trust bundle and monitor template |
| [onboarding.yaml](onboarding.yaml) | One portable baseline for all four estates |
| [policy.yaml](policy.yaml) | Two shared typed values imported by the estates. Common provider and operating policy plus the deployment policy |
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
5. The supplied claim sets illustrate assignment revision 9, which selects workload revision 3. For assignment revisions 7 and 8 request new claims for the same eligible web and publication roles. The fixture assumes the same web choices. Leave private capacity unused unless its authority also serves web. A different assignment digest, placement epoch or set of eligible units needs its own proof. Never replay the revision 3 receipt against another selection.
6. Apply the EC2 mapping in the services mandate to the site's account, region and VPC and match the common state, application tag and each row's component tag. The service directory supplies private addresses. The workload supplies destination ports. `heldExample` and `issuedExample` illustrate preparation results. They establish no prior ownership.
7. Project only the selected site VIPs into public DNS. The private zones and the ACME challenge each require independent rights. Check delegation and prior contents. A controller can verify reachability before activation.

## Deployment policy for the Shop examples

All four estates import `platform/service-delivery@3` from [the policy library](policy.yaml). Its `dependencyCompletion: deployment-success` makes the SDK rule explicit. A terminal success fulfils a deployment dependency. A direct caller can run the complete graph without any monitoring integration. A missing concrete value still needs a material answer.

The delivery policy also decides whether the shared owner can install a missing dependency on demand. A matching `platform/release@1` mandate allows the owner's separate deployment under its grant. Missing or conflicting authority never authorises a write. See [installation modes](../shared-releases.md#on-demand-installation).

| Estate | SDK deployment prerequisites | Additional example controller checks |
|---|---|---|
| Pair | The public and private paths use one authority. For workload 3 deploy private listeners before their names and dependent web service. Deploy the public VIP before the external record | Caller isolation, correct certificate and application response |
| GTM | Separate private and web authorities. The public virtual server deployment precedes the GTM objects | Web and asset requests, redirect and DNS view |
| Global | The public path includes ingress. Join deployments across the selected web authorities. Look up the handoff addresses and local SNAT sources | Probe each selected handoff port and public VIP |
| Four-tier | Resolve gateway, adjacency and release group relationships from inventory. T3 remains external. Require successful T2 deployments in the resolved group before T1 | Exercise both egress paths, the observed return flow and continuity policy |

### Optional host policy

A controller can derive its rollout checks from the same estate and lookups. The following example belongs to the controller's configuration. It is absent from the SDK input documents. The SDK can report which authorities and components were deployed even when this policy is absent.

```yaml
hostRollout:
  checks: std/service-checks@1
  grouping: resolved-deployment-groups
  onMissingEvidence: hold-dispatch
  beforeIngress: [served-identity, application-routes, enforcement, return-path]
  beforeServiceDns: [client-vip, all-required-ports, correct-view]
  afterServiceDns: [authoritative-answer, resolver-view, request-by-name]
```

Deployment-success records and the controller's observations have distinct lifetimes. Expiring a health check leaves the deployment record intact. The controller refreshes the observation before dispatch. A changed native endpoint goes back to the planner.

### Same estate, different lookup

Use [four-tier@3](four-tier.yaml), `shop-four-tier@9`, workload `commerce/shop@3` and the [routed inventory and claims](four-tier-snapshot.yaml). The estate author controls the permitted lookup and grouping rule. The inventory owner supplies the actual membership. The caller supplies accepted facts to the planner.

1. Resolve `device-inventory` to `inventory` through the estate bindings. It uses the inventory reader profile in the shared policy. Bind the actual snapshot, site scope, authority and coverage. The approved web selection has two units per site. The third is a spare.
2. The snapshot reader exposes `sites[site].ingressAdjacencies` as `ingress-adjacency` edges and `gatewayOrder[authority]` as ranked `gateway-order` edges. Check each declared ingress member and both distinct gateway pairs on the selected transit. Preserve priority. A missing fallback cannot be converted into a direct route.
3. Read `sites[site].releaseGroup` as exactly one `release-group` relation per selected site. The canonical group key includes the source authority and scope. The fixture returns `public-ring` for both sites. The initial barrier covers both sites, while each pool remains local.
4. Deploy the public listeners on the four selected web authorities. The fixture deploys both ports together on each authority. This gives four deployment results. The controller separately tests HTTPS and the redirect on each, giving eight service checks. Workload 1 has the same four deployment results but only four service checks.
5. The public publication dependency independently requires the intended VIP deployments at both sites. The host can keep public DNS on hold even when these deployments succeed.

Assume all four T2 deployments succeeded and a subsequent HTTPS probe failed on West 2. Compare three separate planning inputs. Each changed answer needs its own snapshot and validated placement.

| Lookup answer | BIG-IP Control | Example controller |
|---|---|---|
| Both sites → `public-ring` | Four successes. Both T1 steps eligible | Hold both sites at seven of eight service checks |
| East → `ring-a`, West → `ring-b` | Two successes in each group. Both T1 steps eligible | Release East at four of four. Hold West at three of four |
| East → `ring-a`, West missing or ambiguous | Cannot resolve the required deployment group. Request the missing relationship | Hold both sites. Never assume a singleton |

If the West 2 **deployment** failed instead, the SDK would withhold both T1 steps for the shared group. With independent groups it could offer East only. A successful service probe can never supply a missing deployment result. The [worked rehearsal](../shop.md#one-missing-proof) compares the two failures. Any change to material grouping after approval requires a successor decision.

## Join physical address occupancy

The [site snapshot](observations.yaml) defines the conflict key after translating each allocator space to the observed physical network. In these examples East and West have distinct `siteSpace` values. Within a site, every authority using the same routed space participates, including externally owned devices. A different tenant, inventory provider, prefix record or VIP purpose does not create an independent address.

For `gtm` East, expand `east-edge-a/b` on VLAN 109 first. Their fixed self IPs `10.42.9.11` and `10.42.9.12` intersect the private VIP range `.10–.19` even though the services pair owns the VIP. Exclude both from allocation. The services pair uses `.31` and `.32` outside the range. With no other reservations, eight candidates remain before holding `.10`. In the routed placement no edge member uses VLAN 109, so those two exclusions cannot be copied across estates. Query and recheck all actual owners under the allocation guard, including the separately owned SNAT pool where applicable. Partial coverage cannot prove a free address.

## External evidence

- The log sender is a platform exporter in the permitted `shop-edge` subnet. The estate is responsible for a verified BIG-IP log delivery path to it. Its TLS connection to the collectors traverses the private logging VIP even if the public and private VIPs share one pair. This avoids assuming that an appliance can send to its own VIP. Exclude the logging listener from the access-log source to avoid recursion.
- The examples specify desired application behaviour for cache failure and telemetry. Evidence for that behaviour comes from the application owner. They do not configure application processes or database replication.
- The policy uses logical profile names for access, module levels, cipher policy, saves and artefacts. A host must provide concrete grants, supported build facts, approved content digests, device identities, revisions and observations before admission. No secrets, real account access, active policies, signed approvals or provider receipts are included.
