# Proposed input documents

[Design index](../README.md) · [Walkthrough and expected renders](../shop.md) · [Device views](device-views.md) · [Provider recipes](provider-recipes.md)

These are synthetic, reviewable inputs for `estate.design/draft-3`. Each `---` boundary starts another document. The same records could come from programs or independent stores. They are design fixtures. They carry no live authorisation.

Start with [Store and Help](authoring.md) for a small pair. For Shop pick a row in the table below and a workload revision. All twelve combinations use this same authoring model. The only other files needed to understand the physical results are the [device views](device-views.md) and [four-tier details](four-tier.md).

| Estate pin | Assignment ID, select revision 1, 2 or 3 | Baseline assignment | Population and claims | Physical members |
|---|---|---|---|---|
| `pair@17` | `shop-pair` | `baseline-pair` | `pair-inventory@17` | 2 |
| `gtm@17` | `shop-gtm` | `baseline-gtm` | `gtm-inventory@17` | 5 |
| `global@17` | `shop-global` | `baseline-global` | `global-inventory@17` | 14 |
| `four-tier@1` | `shop-four-tier` | `baseline-four-tier` | `routed-inventory@23` | 24 |

| File | Meaning |
|---|---|
| [portable-roots.yaml](portable-roots.yaml) | An application-neutral HA estate, a shared policy and two separate application owners |
| [portable-assignments.yaml](portable-assignments.yaml) | Onboarding, security release, Store and Help assignments, followed by separate inventory and claims |
| [workloads.yaml](workloads.yaml) | Three complete revisions of one Shop application. Select one. No inheritance or hidden incremental patch |
| [shared.yaml](shared.yaml) | WAF, HTTP profile, iRule, TLS settings, trust bundle and monitor template |
| [onboarding.yaml](onboarding.yaml) | One portable baseline for all four estates |
| [policy.yaml](policy.yaml) | A shared typed value imported by the estates. Contains common purpose mappings, provider profiles and operating policy |
| [estates.yaml](estates.yaml) | Pair, site with GTM and two-site global. Each supplies selectors, roles, paths, placement and publication rules |
| [four-tier.yaml](four-tier.yaml) | Additional two-site estate design using the same Shop definition. T3 alone supplies backend SNAT |
| [four-tier-snapshot.yaml](four-tier-snapshot.yaml) | Independently versioned observation set and example claims for the [routed estate](four-tier.md). Includes a spare T2 per site and four static T3 pairs |
| [placements.yaml](placements.yaml) | Independent member and authority snapshots plus placement responses for the first three estates |
| [mandates.yaml](mandates.yaml) | Scoped example restrictions, application names, EC2 selectors, key custody, challenges and probe grants resolved by policy reference |
| [observations.yaml](observations.yaml) | Compact synthetic inventory and provider results. Only the sites selected by the estate enter a run |
| [assignment.yaml](assignment.yaml) | 32 assignments in four groups. Each group has one baseline, four independently owned installed releases and three alternative Shop revisions |

## Resolve one selection

1. Select one Shop assignment revision. The four estates are alternative deployments. Never deploy all of them against the same DNS name. Each Shop ID retains its owner and incarnation across revisions within its estate.
2. Resolve the estate, workload, installed and value imports by exact pin. Select the matching `baseline-<estate>` and the required `release-<resource>-<estate>` assignments. Revisions 1 and 2 require the HTTP profile and WAF. Revision 3 also needs the iRule and trust bundle. Unused assignments grant no authority to deploy. The TLS value and health template create no separate installation.
3. Resolve `policyRefs` under the authenticated owner. Combine the policy's `purposes`, estate `bindings` and the assignment's delegated `purposeMap`. `device-inventory` selects the estate's inventory source. `siteDefaults` supplies fixed interface addresses. The inactive `interface-address` purpose has no writer registration. A managed interface would activate the conditional requirement for a qualified allocator instead.
4. Join the population to `shop-inventory@17` by site. Each `hostOctet` selects the fixed host part of every attached /24 on tagged port 1.1. Management uses its own path. `site-default` resolves to that site's `siteSpace` and route domain. Separate public and private IPAM scopes map into it. Verify the actual network edges before accepting reachability.
5. The supplied claim sets illustrate assignment revision 3. For revisions 1 and 2 request new claims for the same eligible web and publication roles. The fixture assumes the same web choices. Leave private capacity unused unless its authority also serves web. A different assignment digest, placement epoch or set of eligible units needs its own proof. Never replay the revision 3 receipt against another selection.
6. Apply the EC2 mapping in the services mandate to the site's account, region and VPC and match the common state, application tag and each row's component tag. The service directory supplies private addresses. The workload supplies destination ports. `heldExample` and `issuedExample` illustrate preparation results. They establish no prior ownership.
7. Project only the selected site VIPs into public DNS. The private zones and the ACME challenge each require independent rights. Verify delegation, prior contents and reachability before activation.

## Deployment policy for the Shop examples

Supply this pinned policy alongside the estate as the release portion of [PlanningInput.policy](../planning.md#the-callers-view) for all twelve Shop selections. It narrows the estate's existing `release` rules. The same definition and assignment pins are used when the target is empty and when it is already populated.

```yaml
id: platform/service-delivery
revision: "1"
sharedResources:
  defaults: {deployment: preinstalled, retention: retain}
  rules:
    - match: {form: installed, ownerMandate: platform/release@1}
      deployment: on-demand
      retention: retain
readiness:
  beforeFirstWrite: all-required-predecessors
  initialIngress: all-selected-web-targets-and-ports
  serviceDns: verified-destinations-in-view
  onIncomplete: hold
```

Match a rule against the producer's authenticated assignment. One match overrides the specified defaults. Reject conflicting matches. A rule cannot override the owner's grants or widen the selected path. An operator can supply a stricter policy, such as requiring an existing release everywhere. A changed policy needs a new pin and candidate. See the [installation modes](../shared-releases.md#on-demand-installation).

For the first two-site release, `initialIngress` requires all selected web targets at **both** sites before any Shop T1 write. Each site still builds its own pool from its own endpoints. A change to a previously verified site can reuse fresh evidence elsewhere. The DNS rule requires the exact destination and service in the applicable view. The public answer set also needs the estate's `all-selected` coverage. The private view is site-local. See the [worked failure](../shop.md#one-missing-proof).

## Join physical address occupancy

The [site snapshot](observations.yaml) defines the conflict key after translating each allocator space to the observed physical network. In these examples East and West have distinct `siteSpace` values. Within a site, every authority using the same routed space participates, including externally owned devices. A different tenant, inventory provider, prefix record or VIP purpose does not create an independent address.

For `gtm` East, expand `east-edge-a/b` on VLAN 109 first. Their fixed self IPs `10.42.9.11` and `10.42.9.12` intersect the private VIP range `.10–.19` even though the services pair owns the VIP. Exclude both from allocation. The services pair uses `.31` and `.32` outside the range. With no other reservations, eight candidates remain before holding `.10`. In the routed placement no edge member uses VLAN 109, so those two exclusions cannot be copied across estates. Query and recheck all actual owners under the allocation guard, including the separately owned SNAT pool where applicable. Partial coverage cannot prove a free address.

## External evidence

- The log sender is a platform exporter in the permitted `shop-edge` subnet. The estate is responsible for a verified BIG-IP log delivery path to it. Its TLS connection to the collectors traverses the private logging VIP even if the public and private VIPs share one pair. This avoids assuming that an appliance can send to its own VIP. Exclude the logging listener from the access-log source to avoid recursion.
- The examples specify desired application behaviour for cache failure and telemetry. Evidence for that behaviour comes from the application owner. They do not configure application processes or database replication.
- The policy uses logical profile names for access, module levels, cipher policy, saves and artefacts. A host must provide concrete grants, supported build facts, approved content digests, device identities, revisions and observations before admission. No secrets, real account access, active policies, signed approvals or provider receipts are included.
