# Shop through independent T3 SNAT pairs

[Design index](../README.md) · [Estate](four-tier.yaml) · [Assignments](assignment.yaml) · [Observation and selection examples](four-tier-snapshot.yaml) · [Workloads](workloads.yaml) · [Continuity](../continuity.md)

The device views specify what to deploy. The live path tests and failure rehearsals describe a controller's rollout policy. A [successful deployment](../planning.md#deployment-success-and-handover) satisfies the SDK dependency. Control Offsite owns the decision to wait for additional evidence.

Choose `commerce/shop@3` unchanged. On the [small pair](device-views.md#pair) the same LTM group handles public HTTPS and the internal services. The [global example](device-views.md#global) uses automap for origin traffic. Here the estate requires separate, redundant egress authorities. The global projection would fail this estate's path check even if every HTTP probe passed.

This is a synthetic reference case. The management addresses, prefixes, priority values, capacity figures, sync policy and observed selection are illustrative. No live evidence is bundled. The target release must support the chosen forwarding, pool, translation, return and failover behaviour in combination.

## Read the three inputs separately

1. The [four-tier design](four-tier.yaml) declares roles, bindings, traffic, eligibility and continuity. `selectSections` imports only the enumerated sections of the [common policy](policy.yaml). The estate supplies its own traffic and placement rules. Resolve the [assignments](assignment.yaml) for `baseline-four-tier`, the required shared releases and `shop-four-tier` at the chosen revision. The baseline verifies the DNS, ingress, web and private roles. External T3s remain outside that assignment.
2. [Inventory](four-tier-snapshot.yaml) supplies two sites of 12 candidate devices. Resolve the common site and provider fields from [the named base snapshot](observations.yaml), add the two transit VLANs and use only the enumerated source classes. Each site key supplies the site's label. A device's role selects its attachment list. `hostOctet` selects its address within each /24. All device, hypervisor, writer and address assertions need attributable evidence.
3. The second snapshot document is a hypothetical response from the placement authority. It selects two T2s and names one unallocated alternative per site. Verify the claims against current inventory. A device name in this example is neither a live claim nor a write permit. Re-evaluate the claims for each independent assignment.

The T0–T3 sequence describes the **public service**. A separate internal LTM pair within each site fronts the application-only dependencies. This keeps private services off T0 and T1. The private pair also uses the T3 gateways through its own restricted transit network. The worked design does not rely on an arbitrary route through a public listener.

```text
DNS inquiry  ──→ T0 ──→ eligible site VIPs only
Client       ──→ T1 L4 pair ──→ T2 HTTPS/WAF ──→ T3 Amber or Blue ──→ origin
                                     ↑           (backend SNAT)         │
             ←── recorded T1 hop ←───┴──────────── reverse path ←───────┘
Internal app ──→ private LTM ──→ T3 on private transit ──→ internal target
```

## What the planner must render or verify

| Authority | Projection | Exposure and ownership |
|---|---|---|
| T0 | Each site's standalone DNS authority references both eligible site VIPs through monitored server entries, A pool and `shop.example.com` A wide IP | Verify actual delegation, both views and routes. Never publish handoff, private, gateway or SNAT addresses |
| T1 | Exactly one HA configuration authority per site VIP, separate TCP virtual and pool per public port. Destination maps to same-port T2 endpoints. No source translation | One approved writer and sync, two member checks. Use only a sealed, site-local cohort with distinct hypervisors |
| T2 | Per-device handoff virtual, application profiles, WAF bridge, route policy, client identity, optional request ID and origin TLS, real backend address pools. Source translation disabled | Accept only the authorised T1 ingress path. Prove actual receiving attachment, application identity, port and service. No direct backend bypass |
| T2 route dependency | Matching origin prefixes point to the local gateway pool. Each T2 has an explicit preferred T3 pair and a different fallback | Pre-existing platform-owned routes and gateway pools are read dependencies. A missing route needs an owner plan. The application cannot overwrite the device's default route |
| T3 | Each pair owns a floating gateway on each permitted transit, approved forwarding and source restrictions, the backend SNAT identity and the path back | Static external dependency. **Zero** Shop writes, sync, cleanup, retirement or rollback on T3. Separate owner operations may change it under their own continuity checks |
| Private | One internal HA pair per site for PostgreSQL, Redis, OpenTelemetry and log traffic on revision 3. No source translation here | Positive caller classes, isolated VLAN 109, separate private transit and site-local DNS. T3 alone translates the backend source |

The [SDK's other four-layer example](../../planning.md#four-layer-global-estate) uses independently programmed T1 peers. This example deliberately selects manual sync per site. A host whose peers are independently configured must expand the HA delivery into two baselines, writes and recovery proofs. One HA traffic authority can exist under either delivery rule. Neither delivery model says which peer currently serves a traffic group.

### Physical device results

All 24 rows below are represented as 12 paired East and West identities. Prefix each suffix with `east-` or `west-`. Standalone physical IDs, management addresses, hypervisors and observed member roles are in the [snapshot](four-tier-snapshot.yaml). The common onboarding assignment verifies baseline 7 for eligible non-T3 devices. T3 readiness is supplied by its external owner.

| Suffix | East local addresses | West local addresses | Expected role under Shop revision 3 |
|---|---|---|---|
| `dns` | `10.42.11.51` | `10.43.11.51` | Independent DNS writer after exposure gates |
| `edge-a` | `203.0.113.11, 10.42.8.11` | `198.51.100.11, 10.43.8.11` | Proposed T1 writer and current Shop traffic owner |
| `edge-b` | `203.0.113.12, 10.42.8.12` | `198.51.100.12, 10.43.8.12` | T1 sync receiver and separate readback |
| `l7-1` | `10.42.8.21, 10.42.20.21` | `10.43.8.21, 10.43.20.21` | T2 serving, Amber first |
| `l7-2` | `10.42.8.22, 10.42.20.22` | `10.43.8.22, 10.43.20.22` | T2 serving, Blue first |
| `l7-3` | `10.42.8.23, 10.42.20.23` | `10.43.8.23, 10.43.20.23` | Unselected spare, Amber first. No Shop attachment or capacity credit |
| `services-a` | `10.42.9.31, 10.42.22.31` | `10.43.9.31, 10.43.22.31` | Private writer and current private traffic owner, Blue first |
| `services-b` | `10.42.9.32, 10.42.22.32` | `10.43.9.32, 10.43.22.32` | Private sync receiver, same gateway policy |
| `amber-a` | `10.42.20.41, 10.42.22.41, 10.42.7.41` | `10.43.20.41, 10.43.22.41, 10.43.7.41` | Verify current Amber owner and floating identities |
| `amber-b` | `10.42.20.42, 10.42.22.42, 10.42.7.42` | `10.43.20.42, 10.43.22.42, 10.43.7.42` | Verify eligible Amber peer |
| `blue-a` | `10.42.20.43, 10.42.22.43, 10.42.7.43` | `10.43.20.43, 10.43.22.43, 10.43.7.43` | Verify eligible Blue peer |
| `blue-b` | `10.42.20.44, 10.42.22.44, 10.42.7.44` | `10.43.20.44, 10.43.22.44, 10.43.7.44` | Verify current Blue owner and floating identities |

### Traffic objects and priority groups

Use the same [service-aware T1 checks](device-views.md#ingress) for the applicable ports. Keep the four-tier floor of two and preserve the original client source through T2. The [web](device-views.md#web) and [private](device-views.md#private) tables supply only the application fields, ports, checks, backend sockets, issued identities and caller classes. Replace their addressing, ingress and source translation instructions with this estate's rules. The two T2 listening addresses per site come from verified front-end outputs. A local self address needs qualification for the intended service. Otherwise return a requirement for a dedicated handoff VIP and preview the changed identity and paths before use.

The example assumes independent site-sharded databases, one writer in each site. A single global writer requires the [remote-private variant](authoring.md#one-replicated-postgresql-database) and explicit cross-site egress and return evidence. With fixed handoff addresses, render the complete T1 and T2 candidate when selection is sealed. Use the [deployment receipts and endpoint join](../planning.md#a-fixed-address-evidence-gate). The controller can then test HTTPS and the redirect from ingress. Verify port lockdown and exclude management responses. A newly allocated, previously unknown handoff address requires a subsequent exact plan.

| Site | Public and internal destinations | T1 pool for each required port | Amber web / private gateway → backend source | Blue web / private gateway → backend source |
|---|---|---|---|---|
| East | `203.0.113.40` and `10.42.9.10` | `10.42.8.21` and `10.42.8.22` | `10.42.20.51 / 10.42.22.51 → 10.42.7.81` | `10.42.20.52 / 10.42.22.52 → 10.42.7.82` |
| West | `198.51.100.40` and `10.43.9.10` | `10.43.8.21` and `10.43.8.22` | `10.43.20.51 / 10.43.22.51 → 10.43.7.81` | `10.43.20.52 / 10.43.22.52 → 10.43.7.82` |

Use two distinct pool purposes. The application pool selects an actual backend IP and service port. The gateway pool selects a next hop for that routed destination. A gateway never replaces an EC2 address in an application member list. For `east-l7-1` the route to `10.42.1.0/24` uses the web transit pool containing `10.42.20.51` at priority 20 and `10.42.20.52` at priority 10. For `east-l7-2` reverse the priorities. Use the private gateway addresses with Blue preferred for `east-services`. A prefix match alone cannot permit a forbidden destination. Require the exact allowed sockets, source attachment, routing context and return path.

One member represents each pair's floating gateway. With a threshold of one active member, loss of the preferred gateway can admit the other priority group. Prove the actual through-path health mechanism and active selection on the exact build. A successful response from a gateway address may coexist with a broken upstream path. Restoration of higher priority can automatically attract new connections. The recovery gate must be enforced by qualified monitor or eligibility behaviour on the device, or by the platform owner's controls. A host callback after failback cannot prevent premature traffic.

F5 documents [routes through a gateway pool](https://docs.f5.com/cli/tmsh-reference/17.0.0/modules/net/net_route/), [member priorities and the activation threshold](https://docs.f5.com/cli/tmsh-reference/17.0.0/modules/ltm/ltm_pool/) and [Auto Last Hop on virtual servers](https://techdocs.f5.com/kb/en-us/products/big-ip_ltm/manuals/product/ltm-concepts-11-5-1/3.html). These are separate features. Require a supported target-specific composition and live proof before this example can qualify.

## Deployment order

The [estate rules](four-tier.yaml) select the lookup functions and the [site observations](four-tier-snapshot.yaml) supply gateway order, ingress adjacency and release group membership. The two sites share `public-ring` in this example. See [the same estate with different observations](README.md#same-estate-different-lookup) for two independent groups and an incomplete answer.

For deployment, follow the resolved graph from origins towards clients. T3 supplies externally owned gateway facts. Successful shared and internal deployments feed the T2 stages. Once the four required T2 units succeed and their values are bound, BIG-IP Control offers T1. Successful T1 deployments expose the T0 step. The [eight-check example](../shop.md#one-missing-proof) is the controller's separate decision to delay otherwise eligible work.

The rest of this chapter describes how a controller can qualify a production rollout and manage loss scenarios. None of the traffic rehearsals below is a mandatory SDK callback.

## Prove both directions

Use a synthetic East request from `192.0.2.201:51000` for `shop.example.com`. The sample origin ranges for revisions 1 and 2 also use documentation space. Distinguish the outside ingress and origin routing contexts, and verify those paths independently. The ports below illustrate one possible trace. A real device can select different ephemeral ports.

| Point and space | Forward observation | Return obligation |
|---|---|---|
| Outside → T1, public VLAN 101 | Client to `203.0.113.40:443` | T1's client side returns the VIP to the client through the proved outside adjacency |
| T1 → T2, VLAN 108 | Example client source retained to `10.42.8.21:443` | T2's client side returns to the observed T1 sender MAC and VLAN for that flow. T1 must have the corresponding mapping |
| T2 → Amber, VLAN 120 | After termination, T2 opens a separate, authenticated connection with the preserved client address and example source port 52001 to `10.42.1.21:8443`. Next hop `10.42.20.51` | T3 must associate the flow with the correct T2 sender and ingress. T2 must receive the reversed connection for that backend leg |
| Amber → origin via VLAN 107 | Source becomes `10.42.7.81:53001`. Destination stays `10.42.1.21:8443` | Origin replies to `10.42.7.81:53001` through the expected routing domain. Amber reverses SNAT and uses the captured T2 adjacency |
| Private example, VLANs 109 and 122 | Web `10.42.1.21` → `10.42.9.10:5432` → `10.42.3.11:5432` via `10.42.22.52`. Blue exposes source `10.42.7.82` | Blue reverses SNAT to the private LTM. The LTM returns the private VIP identity to the authorised web client. Public, asset and edge-log callers cannot use this DB path |

A forwarded client address does not identify a trusted intermediary. Prove ingress restrictions by isolated VLAN and authorised attachment, anti-spoofing and adjacency controls. Never substitute a source-IP allowlist of T1 self addresses for traffic whose client address is preserved. Validate routing domains and port uniqueness across all simultaneously active proxies. If preserved source tuples cannot be disambiguated on the shared transit, require a qualified isolation mechanism or refuse the placement.

Collect effective per-object and inherited auto-last-hop settings, observed ingress and return VLAN, current peer identity and last-hop MAC, original and translated tuples, connection identities and fresh bidirectional observations. The two TLS legs have different connections. Correlate them to the application request. Automatic last-hop selection concerns the directly observed sender. It cannot repair an incorrect origin route or reconstruct lost state. A routed middlebox or unexpected MAC change needs explicit evidence at the new boundary. Auto-last-hop enabled in a configuration is insufficient on its own.

Keep distinct receipts for gateway reachability, per-pool membership and health, active priority, HA traffic-group owner, running versus saved and synchronised state, the served certificate and enforcement, end-to-end response and translated return traffic. Repeat on the fallback and after recovery. Deny a direct T2 route to an origin, T3 SNAT on the wrong address, a cross-site member, a missing reverse adjacency and an unauthorised internal source. No direct fallback is allowed when both gateways are down.

## What changes by workload

| Same estate, different workload pin | T1 virtuals | T2 virtuals | Private virtuals | Managed VIP slots | Egress |
|---|---:|---:|---:|---:|---|
| Website 1 | 2 | 4 | 0 | 2 | Website HTTP origins over T3 |
| Website and assets 2 | 4 | 8 | 0 | 2 | Both HTTP pools over T3. Redirect terminates on T2 |
| AWS Shop 3 | 4 | 8 | 8 | 4 | TLS origin connections and all four private services over T3 |

Count one configuration per synchronised group. In all cases there are 24 physical views, two unallocated T2 spares, eight static T3 members and two DNS writers. The 80 redirect has its own T2 handoff proof. A failed required West deployment blocks global publication. A failing West service probe can independently hold the controller’s dispatch. Existing direct routes and cached clients still require independent protection.

## Rehearse the transition

1. **Capacity before loss.** Each site needs 1,000 new public connections per second. Two T2s with 600 each can carry 1,200. Under loss of either T3 pair the survivor supports 2,000 against 1,000 public, 200 private, at most 600 other and 100 overlap. Margin is 100. At 701 other the total reaches 2,001 and the wave fails. Require separate current evidence for SNAT ports, established flows, TLS and throughput. These fixture figures exercise arithmetic only.
2. **Evacuate East T2 1.** With only two serving paths, removing one violates the minimum. Claim slot 3 for overlap, check hypervisor separation, install the exact versions, qualify both gateway paths and obtain port-specific handoff proofs. Admit a successor T1 pool with the third member. Verify traffic before withdrawing new connections from slot 1. Require zero remaining flows for 30 seconds, persistence clearance and a 600-second hold-on-timeout rule. Keep the prior configuration under the rollback policy. Release the old slot only after verification and retention allow it.
3. **Lose an entire Amber pair during drain.** Distinguish a peer failover inside Amber, where the gateway might stay healthy, from loss of the whole gateway. Verify Blue's new connections, source `10.42.7.82` and return path. Check real headroom for every consumer. Retain the cost of unresolved old connections and freeze further disruptive changes. A different pair cannot be assumed to have Amber's connection state. Report lost sessions separately. If the required service continuity cannot be proven, hold exposure or run the authorised mitigation. Restore eligibility only with operational checks.
4. **Active/active maintenance variant.** Replace the T1 serving policy with a separately approved active/active scenario. In the trial, A holds Shop and a second group, B holds a third. The required capacities are 40, 25 and 30 units. At 100 verified units B can carry 95. At 90 it cannot. Enumerate all groups, even those invisible to the requesting application. Obtain owner approvals, fence reacquisition, move one group at a time, prove new owners, readback, both return paths and drain, then verify A holds zero groups. Unknown group coverage, a later transfer back, insufficient reserve or inability to meet the required failure policy blocks maintenance. A config sync alone never evacuates traffic.
5. **Recover.** Inspect uncertain work first. Requalify the prior projection, capacity and rights before any inverse. Reject the old certificate after revocation or a reassigned address. An unverified T1 path retains its T2 and shared dependencies. No recovery branch writes T3.
