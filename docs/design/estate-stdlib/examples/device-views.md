# Reading the managed configuration by device

[Inputs](README.md) · [Expected counts and changes](../shop.md) · [Native object mapping](../integration.md#a-concrete-expansion)

The SDK deploys these configuration units in dependency order. A successful unit makes its dependent work eligible once the remaining inputs are bound. The live traffic checks, readiness decisions and publication holds below describe the optional controller rollout. Device-side monitors remain part of the rendered configuration.

This page covers the first three estates. See the [fourth estate](four-tier.md) for a separate T3 SNAT layer. Its ingress restrictions, source translations and return path differ from those below.

Choose the estate, a physical row and the workload revision. Read the member settings, then the named blocks in that column. The blocks contain the effective **managed intent** for these fixtures. Sharing a block between rows means the intended values are the same in that scope. There is no implicit default application on other devices. The planner must also report unobserved, unsupported and borrowed items as such.

This is a review of proposed results. A loadable configuration additionally requires the target build and schema, real policy content, cryptographic material, expected existing objects and state, and an authorised writer. Nothing here reconstructs an appliance's unmanaged configuration or asserts a successful live deployment.

## Member and group settings

All rows use the platform definition at revision 7. Check physical ID, trusted management route, qualified build, required capability licensing, module provisioning, scoped access, time, network, delivery and persistence. Pair and GTM verify an existing baseline. Global proposes convergence. The explicit management addresses and physical IDs are in the [inventory snapshots](placements.yaml). Use the management name rule, site-local resolver and time server, platform-admin policy and approved save scope. The service landing area is `/Commerce` in route domain 0. Shared installations resolve separately in their permitted folder.

| Site | Management network | Resolver | Time server | Public subnet | Internal site prefix |
|---|---|---|---|---|---|
| East | `10.42.250.0/24` | `10.42.250.53` | `10.42.250.123` | `203.0.113.0/24` | `10.42` |
| West | `10.43.250.0/24` | `10.43.250.53` | `10.43.250.123` | `198.51.100.0/24` | `10.43` |

Every listed self address is member-local with a /24 prefix. Interface 1.1 carries tagged VLAN 101 for public, 108 for handoff, 109 for private, 107 for origins and 111 for DNS. Verify the [declared gateways, origin networks and return paths](observations.yaml). These local addresses stay with the platform owner. Deny unlisted self-IP services and verify the actual lockdown policy on each member. The distinct floating VIPs below belong to the workload's managed slots. Project each floating VIP into one managed `ltm/virtual-address` in its traffic group. Retain the public address while either port uses it. The T2 handoff explicitly borrows a qualified local attachment.

A pair's `a` member is the proposed writer. `b` verifies the same group configuration after manual sync. Both must still prove writer eligibility, group membership, current traffic ownership, expected sync direction, saved state and service readiness. The sync group is `/Common/<authority>-sync` and service traffic group `/Common/traffic-group-1`. The standalones are independent. Verify the corresponding target for each DNS change.

### Pair

| Member | Local self addresses in public, origins, private order | Website | With assets | AWS Shop |
|---|---|---|---|---|
| east-edge-a | `203.0.113.11`, `10.42.7.11`, `10.42.9.11` | Web 1 | Web 2 | Web 3 + Private |
| east-edge-b | `203.0.113.12`, `10.42.7.12`, `10.42.9.12` | Web 1 | Web 2 | Web 3 + Private |

One external DNS owner publishes the East A record after service verification. Neither LTM receives a GTM configuration.

### Site with GTM

| Member | Local self addresses | Website | With assets | AWS Shop |
|---|---|---|---|---|
| east-edge-a | `203.0.113.11`, `10.42.7.11`, `10.42.9.11` | Web 1 | Web 2 | Web 3 |
| east-edge-b | `203.0.113.12`, `10.42.7.12`, `10.42.9.12` | Web 1 | Web 2 | Web 3 |
| east-services-a | `10.42.9.31`, `10.42.7.31` | Baseline only | Baseline only | Private |
| east-services-b | `10.42.9.32`, `10.42.7.32` | Baseline only | Baseline only | Private |
| dns-east | `10.42.11.51` | DNS East | DNS East | DNS East |

### Global

| Member | Local self addresses | Website | With assets | AWS Shop |
|---|---|---|---|---|
| east-ingress-a | `203.0.113.11`, `10.42.8.11` | Ingress 1 | Ingress 2 | Ingress 2 |
| east-ingress-b | `203.0.113.12`, `10.42.8.12` | Ingress 1 | Ingress 2 | Ingress 2 |
| east-l7-1 | `10.42.8.21`, `10.42.7.21`, `10.42.9.21` | Web 1 | Web 2 | Web 3 |
| east-l7-2 | `10.42.8.22`, `10.42.7.22`, `10.42.9.22` | Web 1 | Web 2 | Web 3 |
| east-services-a | `10.42.9.31`, `10.42.7.31` | Baseline only | Baseline only | Private |
| east-services-b | `10.42.9.32`, `10.42.7.32` | Baseline only | Baseline only | Private |
| dns-east | `10.42.11.51` | DNS Global | DNS Global | DNS Global |
| west-ingress-a | `198.51.100.11`, `10.43.8.11` | Ingress 1 | Ingress 2 | Ingress 2 |
| west-ingress-b | `198.51.100.12`, `10.43.8.12` | Ingress 1 | Ingress 2 | Ingress 2 |
| west-l7-1 | `10.43.8.21`, `10.43.7.21`, `10.43.9.21` | Web 1 | Web 2 | Web 3 |
| west-l7-2 | `10.43.8.22`, `10.43.7.22`, `10.43.9.22` | Web 1 | Web 2 | Web 3 |
| west-services-a | `10.43.9.31`, `10.43.7.31` | Baseline only | Baseline only | Private |
| west-services-b | `10.43.9.32`, `10.43.7.32` | Baseline only | Baseline only | Private |
| dns-west | `10.43.11.51` | DNS Global | DNS Global | DNS Global |

## Configuration blocks

The numbers in a block name distinguish the effective contents. A block applies only to the rows selecting it. The [name function](../identity.md) resolves native paths inside each authority. Use the same path on both members of a sync group. A row marked baseline only has no Shop object. Leave other owners' objects intact.

### Web

**All variants.** The pair and GTM site listen on `203.0.113.40` on public VLAN 101. Global listeners instead use the first local address in the selected L7 row, on VLAN 108, restricted to the site's ingress SNAT addresses. Receive TCP 443, terminate HTTPS for `shop.example.com` with the effective `platform/client-tls@6` settings, and borrow `platform/http@4` plus blocking `commerce/shop-waf@12` through the verified policy bridge. Require the exact qualified host, profile, parent and attachment proofs. Use round-robin pools without persistence and source translation by automap toward origins. Name each pool and monitor from the backend identity. Probe each selected path.

| Component | Web 1 | Web 2 | Web 3 |
|---|---|---|---|
| Identity | Imported `commerce/webshop@r8` | Same pin | Issued Shop version `issued-r1` under Let's Encrypt with DNS-01 and approved key custody |
| Routing | Website only | `/assets/` prefix first, website default | Same ordered routes |
| Redirect | None | TCP 80, HTTP 308 to fixed `https://shop.example.com` preserving path and query | Same redirect |
| Website pool | `192.0.2.21:8080` and `192.0.2.22:8080` | Same two HTTP members | EC2 private web addresses below, TLS port 8443 |
| Assets pool | Absent | `192.0.2.31:8080` and `192.0.2.32:8080` | EC2 private asset addresses below, TLS port 8443 |
| Health | HTTP `/readyz`, 200, minimum one | Both pools checked independently, minimum one each | HTTPS `/readyz`, 200, minimum two website and one asset |
| Additional attachments | None | None | `platform/request-id@3`, access log path, authenticated origin profiles using `platform/origin-trust@5` |

| Site | Web 3 website members, SNI and verification name `web.shop.internal` | Web 3 assets members, SNI and verification name `assets.shop.internal` | Platform log sender |
|---|---|---|---|
| East | `10.42.1.21:8443`, `10.42.1.22:8443` | `10.42.2.31:8443`, `10.42.2.32:8443` | `10.42.10.16` |
| West | `10.43.1.21:8443`, `10.43.1.22:8443` | `10.43.2.31:8443`, `10.43.2.32:8443` | `10.43.10.16` |

For Web 3 record request ID, route, status, duration and upstream. Verify delivery through the platform sender to the private logging VIP. Exclude the logging path from its own access-log feed. Resolve actual log transport and origin TLS selection against target support. A success on one route does not qualify another.

### Ingress

**Ingress 1** has a public TCP 443 virtual. **Ingress 2** also has an independent TCP 80 virtual. Both are restricted to VLAN 101. Keep application payloads unchanged. Borrow the verified platform SNAT pool for VLAN 108, `10.42.8.61` and `10.42.8.62` at East or `10.43.8.61` and `10.43.8.62` at West. The member-local self IPs remain separate. Use round-robin pools without persistence. T2 permits only those two translated sources in the same site. Hold if either the WAF or application needs the original client address. No TLS termination, HTTP policy, WAF or redirect at T1. The SDK waits for the selected T2 deployments. In the managed example, the controller also requires both service-specific T2 checks per port at each site for initial or expanded exposure. The incident floor of one applies only to a separately admitted reduction after proven failure.

| Site | Public destination | Pool for 443 | Additional pool for 80 |
|---|---|---|---|
| East | `203.0.113.40` | `10.42.8.21:443`, `10.42.8.22:443` | `10.42.8.21:80`, `10.42.8.22:80` |
| West | `198.51.100.40` | `10.43.8.21:443`, `10.43.8.22:443` | `10.43.8.21:80`, `10.43.8.22:80` |

**Local protection on both T1 estates.** Attach a qualified application-aware monitor to each handoff pool. On 443 verify SNI, Host, path `/readyz` and the expected 200 from the intended origin path. On 80 verify the fixed-host redirect, status and location independently. Confirm the effective action that removes a failed member from new selection, then test with all origins unavailable and with a management service responding. The two ports have separate evidence and deadlines. Reject a TCP-only check or an unqualified local reaction. Return [maintenance conditions](../maintenance.md) to the host for longer-lived decisions.

### Private

Only AWS Shop selects this block. Use one site-local VIP on VLAN 109, four distinct TCP destinations, TLS pass-through, source restrictions and automap toward the origins. Deny other callers. Apply the exact union of the two caller networks for OTLP. Use round-robin without persistence and require the site-specific authenticated probe grants for PostgreSQL and Redis. East web and assets are `10.42.1.0/24` and `10.42.2.0/24`. West uses `10.43.1.0/24` and `10.43.2.0/24`. The permitted edge source is the corresponding `10.42.10.0/27` or `10.43.10.0/27`. Verify translation and effective ingress at the virtual.

| Listener and private A name | East VIP → members | West VIP → members | Callers and gate |
|---|---|---|---|
| `db.shop.internal` | `10.42.9.10:5432 → 10.42.3.11:5432` | `10.43.9.10:5432 → 10.43.3.11:5432` | Web, exactly one authorised writable PostgreSQL primary |
| `cache.shop.internal` | `10.42.9.10:6379 → 10.42.4.11:6379` | `10.43.9.10:6379 → 10.43.4.11:6379` | Web, authenticated Redis PING |
| `otel.shop.internal` | `10.42.9.10:4317 → 10.42.5.11:4317, 10.42.5.12:4317` | `10.43.9.10:4317 → 10.43.5.11:4317, 10.43.5.12:4317` | Web and assets, collector readiness |
| `logs.shop.internal` | `10.42.9.10:6514 → 10.42.6.11:6514` | `10.43.9.10:6514 → 10.43.6.11:6514` | Edge sender, TLS and log delivery |

Each private A record becomes eligible when its own virtual server deployment succeeds and the address and site-specific view are known. Use a TTL of 60 seconds. In the managed rollout the controller tests permitted and denied paths before submitting each record, then verifies resolution and use from the intended caller. No private name, port or address enters a public pool, route, redirect or wide IP.

### DNS

Successful public virtual server deployments satisfy the [SDK publication dependency](../planning.md#inside-out-deployment). Control Offsite can require additional service checks before the first DNS write. An ACME validation record has a separate owner and cannot steer traffic.

**DNS East** has an eligible East server virtual representing `203.0.113.40:443`. **DNS Global** adds West at `198.51.100.40:443`. Each DNS authority needs its own qualified site and server references, server virtual entries, monitored A pool with the matching entries and A wide IP `shop.example.com`. The eligible set contains public addresses only. Balance eligible public answers by round robin without persistence at a TTL of 120 seconds. Use the same TTL for the external A record on the standalone pair. The 80 redirect has a separate readiness check on revisions 2 and 3. Prove delegation, desired answers, stale-answer handling and serving health before completing cutover.

### Reading one row end to end

For global `west-l7-2` with AWS Shop, the member's management address is `10.43.250.21`. The listener destinations are `10.43.8.22:443` and `10.43.8.22:80`. Accept the West ingress SNAT pool at `10.43.8.61` and `10.43.8.62`. Apply Web 3, including the West EC2 pools, trust and logging. Emit two West handoff records after verification. There is no public VIP, private service virtual or wide IP on this device. Its private self address `10.43.9.22` does not make it the owner of the private service VIP. If it never reports port 80, the West redirect pool lacks its second proof even if both HTTPS members are healthy.
