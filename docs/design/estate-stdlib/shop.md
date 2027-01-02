# Shop examples and expected plans

[Design index](README.md) · [Input documents](examples/README.md) · [Managed configuration by device](examples/device-views.md) · [Control Offsite review](review.md)

For the local SDK call, follow the [exact pair trace](implementation/driver.md#one-pair-from-an-empty-start). Compare a successful WAF installation with [P05](implementation/conformance.md#fault-definitions), where the WAF is refused. In both cases the HTTP owner retains its own successful work.

**Read the examples in two layers.** [Successful deployments](planning.md#deployment-success-and-handover) release the SDK's configuration dependencies. A controller such as Control Offsite can apply the additional service tests described here before calling the SDK again. The same workload, estate and material outputs support either caller.

The [three workload revisions](examples/workloads.yaml) describe the application at different levels of complexity. Each can be paired unchanged with the [pair, GTM and global estates](examples/estates.yaml) or the [routed four-tier estate](examples/four-tier.yaml). The following results are expected design outcomes with [synthetic observations](examples/observations.yaml). They are deliberately at the level of managed configuration and proof, independent of which qualified BIG-IP codec emits the change.

## Where the names come from

| Name | Declared by | Resolution |
|---|---|---|
| `public` | Workload | An address slot used by web and redirect |
| `publicIp` | Workload | A local alias for the address capacity contract |
| `public-web` | Workload requirement and estate purpose map | A business purpose. For GTM East it selects the allocator for prefix 4201 in the mapped East public space |
| `estate-ipam` | Estate | Provider instance implementing NetBox IPAM through the qualified allocator route. The pair instead selects `localRange` |
| `shared-certificates` | Workload purpose and estate provider catalogue | Certificate lookup purpose, mapped here to a provider with the same spelling |
| `commerce/webshop` | Certificate owner | Customer registry key. The workload requests version `r8` and coverage of `shop.example.com` |
| `commerce/shop-waf` | Application security | Installed policy at revision 12, verified independently on each serving L7 authority |
| `shop-web` | Application caller class, mapped by the estate | East private source group `10.42.1.0/24`, West `10.43.1.0/24` |
| `svc-901` | Customer ID issuer | Opaque child identity for `listener/web`. The placement rule may include it in a native name |

The [shared policy value](examples/policy.yaml) contains the default provider catalogue. The [assignments](examples/assignment.yaml) connect each definition to one estate. Their [mandates](examples/mandates.yaml) constrain routes, principals and application choices. A purpose or profile name has no special meaning outside a registration. A customer can change the underlying allocator without editing a workload. Existing live records still require a binding migration if authority changes.

## The nine expected combinations

The first matrix below covers the three estates in `estates.yaml`. A [fourth estate](examples/four-tier.md#what-changes-by-workload) adds three comparisons using the very same workload pins. It keeps backend SNAT on static T3 pairs and requires per-path failover and reverse-flow evidence. Do not copy the automap settings below into that topology.

Count one listener per logical native destination on each configuration authority, once for a synchronised pair. Count distinct managed address slots per site. The fixed T2 self addresses belong to onboarding. These counts exclude DNS listeners, monitors, profile dependencies, any implementation-specific helper objects and the external services.

| Workload | Estate | Public edge listeners | T2 listeners | Private listeners | Address slots | Public answers |
|---|---|---:|---:|---:|---:|---|
| 1 · Website | Pair | 1 | 0 | 0 | 1 | External East A |
| 1 · Website | GTM | 1 | 0 | 0 | 1 | GTM East |
| 1 · Website | Global | 2 | 4 | 0 | 2 | GTM East and West |
| 2 · Website and assets | Pair | 2 | 0 | 0 | 1 | External East A |
| 2 · Website and assets | GTM | 2 | 0 | 0 | 1 | GTM East |
| 2 · Website and assets | Global | 4 | 8 | 0 | 2 | GTM East and West |
| 3 · AWS Shop | Pair | 2 | 0 | 4 | 2 | External East A |
| 3 · AWS Shop | GTM | 2 | 0 | 4 | 2 | GTM East |
| 3 · AWS Shop | Global | 4 | 8 | 8 | 4 | GTM East and West |

## 1. Website on one HA pair

1. Resolve `shop-pair@7` to `commerce/shop@1` and `pair@19`. Join `baseline-pair` to the [member snapshot](examples/placements.yaml). Verify platform baseline 7 on `east-edge-a` and `east-edge-b`. Select one LTM configuration authority. The active role, eligible writer and sync direction require separate evidence.
2. Resolve the workload, web and website backend identities. Join `release-shop-waf-pair` and `release-http-pair`. On an empty pair the [deployment policy](examples/README.md#deployment-policy-for-the-shop-examples) adds two owner stages. Security applies the WAF. Network platform qualifies the vendor parent and creates the HTTP profile. Verify both releases on both peers. On a populated pair reuse each verified pin independently. Resolve the public slot. On initial creation the selected local allocator supplies `203.0.113.40`. Verify the pinned certificate and key handle and TLS settings.
3. Build the concrete projection below. Include local native reference keys, desired owned fields, dependencies and observed before-images. Every existing object needs ownership or a declared borrowed relationship.
4. Qualify, review and admit the change. Verify durable address rights before possible exposure. Prepare the monitor, pool and client TLS assets. Verify the configured website minimum and register pending attachments before use. Verify required sync, persistence and peer configuration. A controller can request restricted staging and test the actual serving role.
5. A successful virtual server deployment makes the external A record eligible. In the managed example, Control Offsite first probes the VIP with the correct SNI and Host, expected certificate, WAF enforcement and response. The controller can withhold the DNS change, then verify the answer and request by name after publication.

| Concrete managed projection | Effective value |
|---|---|
| Virtual address | `203.0.113.40` on `/Common/traffic-group-1`. Both web and redirect reference this slot in revision 2 |
| Pool `/Commerce/east-edge-be-011-website` | TCP `192.0.2.21:8080` and `192.0.2.22:8080`, plain HTTP to the origins, return via estate SNAT |
| Monitor `/Commerce/east-edge-be-011-ready` | HTTP `/readyz`, expected 200, at least one ready member |
| Client TLS | Workload-owned profile from `platform/client-tls@6`, certificate `commerce/webshop@r8` and key handle |
| Borrowed | Verified `platform/http@4` and `commerce/shop-waf@12` in blocking mode |
| Virtual `/Commerce/east-edge-svc-901-web` | `203.0.113.40:443` on public VLAN, HTTPS for `shop.example.com`, required profiles and WAF, default pool website |
| Exposure | Only public A `shop.example.com → 203.0.113.40`. No GTM work |

The writer's view shows one set of managed objects. The peer's view shows the same intended state, expected sync receipt and its own readback. A failover alone preserves the name and IP. A one-member sync failure blocks publication and prevents a [successful pair result](cars.md#the-comparison-is-functional).

## 2. Add assets and move publication to GTM

On the same estate, changing revision 1 to 2 keeps the web identity and address. Both backends derive a five-second monitor with a 16-second timeout from `platform/health@2`, overriding its path to `/readyz`. The new rules select `/assets/` before the default website route. A second pool receives `192.0.2.31:8080` and `192.0.2.32:8080`, with the same health path and minimum of one. TCP 80 redirects to the fixed HTTPS host using 308 and retains path and query. Verify a representative website request, an asset request and the redirect. Neither the redirect nor a pool needs a second public VIP.

With the GTM estate the pair is still the HTTPS authority. Prove delegation and any existing DNS ownership early. The LTM virtual deployment satisfies the SDK dependency for GTM. In the managed example the controller delays the first Shop GTM write until the VIP passes the website, asset and redirect tests. Then create the required site/server representation, listener reference, monitored answer pool and A wide IP in dependency order. Verify the answer and served result. The private pair is idle for this workload. Moving an already live name from one authority to another needs an explicit transfer and convergence plan. Selecting another estate in the examples models a separate deployment.

## 3. AWS Shop across two sites

Revision 3 requests one independent writable database per site, with a separate data shard in each site. A single replicated database needs the [deployment-wide writer rule](examples/authoring.md#one-replicated-postgresql-database) and remote-private routing proof. Also confirm the client identity required at WAF and logging. T1 source translation hides the original address from T2. A source-dependent policy disqualifies this variant unless an approved mechanism preserves its required identity.

The service graph has distinct paths. DNS answers a question. It does not carry the HTTP connection.

```text
Public DNS request → T0 BIG-IP DNS → eligible site VIP
Client → T1 public TCP → site-local T2 HTTPS/WAF → AWS website or assets
Web servers → private BIG-IP VIP → PostgreSQL or Redis
Web and assets → private BIG-IP VIP → OpenTelemetry collectors
Edge log sender → private BIG-IP VIP → TLS syslog receivers
```

### Expected device views

| Devices | Managed intent and verification |
|---|---|
| `east-ingress-a/b` | One T1 group. `203.0.113.40:443` and `:80` forward unchanged TCP payloads to separate same-port pools of `10.42.8.21` and `.22`. Public ingress only, handoff SNAT, peer convergence and serving check |
| `west-ingress-a/b` | Same shape for `198.51.100.40` and `10.43.8.21`, `.22`. No East handoff member |
| `east-l7-1`, `east-l7-2` | Two independent T2 authorities. Each owns its own handoff listeners on `10.42.8.21` or `.22`, restricted to T1. Both terminate TLS, attach the WAF, HTTP profile and request ID iRule, route HTTP and forward to East origins |
| `west-l7-1`, `west-l7-2` | Independent listeners on `10.43.8.21` and `.22`, same policy pins, West origin pools and verified local handoff |
| `east-services-a/b` | One private group on `10.42.9.10`, four source-restricted listeners, service pools and private-side SNAT |
| `west-services-a/b` | One private group on `10.43.9.10`, equivalent West policy and site-local targets |
| `dns-east`, `dns-west` | Two independent DNS writers in this example. Each projects the same eligible public sites for `shop.example.com` after both T1 deployments succeed. The host can hold either write for its own checks. No private records in the public answer set |

The private tier here hosts internal application services. A different [four-layer example](../planning.md#four-layer-global-estate) uses a static egress tier and independently configured T1 peers. Both are legitimate estate choices. A planner must read the delivery mode and role graph each time.

### Resolved pool and certificate inputs

The `origins` requirement names `application-origins`. `shop-global@9` selects `ec2`. The services mandate maps `commerce` and `shop-web` to `Application=shop` and `Component=web`. At East, EC2 membership uses the configured account, VPC, region, running state and application/component tags. Website yields `10.42.1.21:8443` and `.22:8443`, with both required ready. Assets yields `10.42.2.31:8443` and `.32:8443`, with at least one ready. T2 uses authenticated upstream TLS for the named backend and the verified trust bundle. West substitutes its `10.43` networks. A complete membership read is still subject to health and reachability tests.

The workload asks for a public server identity. The services mandate selects the issuer, custody scope and exact permitted TXT change. The certificate workflow obtains a pinned Let's Encrypt certificate for `shop.example.com` through the separate validation-zone grant. Assume an approved shared key custody domain for these T2 members and one issued version for this example. Each placement proves installation and the correct served leaf. An estate prohibiting key sharing must resolve separate key and issuance slots before preview. The previous working leaf remains protected during transition.

| Private name | TCP port | Permitted caller | East destination after the private VIP | Check |
|---|---:|---|---|---|
| `db.shop.internal` | 5432 | Web only | `10.42.3.11:5432` | Exactly one approved writable primary and authenticated application-path check |
| `cache.shop.internal` | 6379 | Web only | `10.42.4.11:6379` | Authenticated TLS PING and correct service role |
| `otel.shop.internal` | 4317 | Web and assets | `10.42.5.11:4317` and `.12:4317` | Collector readiness and a permitted telemetry path |
| `logs.shop.internal` | 6514 | Edge sender only | `10.42.6.11:6514` | TLS connection and evidence of delivery where required |

Each private name resolves to the same site-local private VIP in its own DNS view. All four services traverse BIG-IP. The client verifies the service name at the actual backend under TLS pass-through. The database owner supplies replication and primary fencing. A writable connection test cannot establish cluster leadership by itself. A wrong or ambiguous primary holds database readiness. Application fallback rules never permit public access or direct bypass of a required VIP.

### Stage trace

The global estate joins all selected web authorities. The [four-tier variant](examples/README.md#same-estate-different-lookup) obtains the same group from inventory. Each row describes a dependency boundary. The SDK can offer independent branches concurrently. A direct caller uses the middle column. Control Offsite can also apply the right column before dispatching the next step.

| Stage | BIG-IP Control completion and outputs | Optional host rollout decision |
|---|---|---|
| Platform and inputs | Resolve placement, identity, address rights, private directory and EC2 sets. For the four-tier variant also bind the existing T3 gateways without a T3 write | Test the origin and return paths, including both T3 alternatives where present |
| Shared and TLS | Deploy or reuse the exact HTTP profile, WAF, iRule and trust bundle. Bind the issued material and keys. Include required native policy apply and group operations | Check a staged attachment and security approval |
| Private services | Deploy the four restricted virtuals on 5432, 6379, 4317 and 6514. Each successful virtual makes its own private record eligible | Test the database role, authenticated cache, telemetry, log delivery and caller isolation |
| Internal DNS | Deploy the private records in the intended site view. Supply the completed dependencies to web | Check resolution and application-side use by name |
| T2 | Deploy one unit per selected web authority. Bind the [deployed endpoints](planning.md#t2-selection-and-t1-pool-construction) and successful receipts. Four of four makes T1 eligible | Check eight handoff endpoints, including HTTPS, redirect, TLS, WAF, both routes and return |
| T1 | Deploy the ingress pools and virtuals at both sites. Successful delivery of both site units makes T0 eligible | Test the real client path through each public VIP before submitting DNS |
| T0 | Deploy each DNS writer's exact answer set. Return successful deployment when all required writes complete | Verify the authoritative and resolver views and an end-to-end request by name |

The workload's monitor configuration and failure behaviour are still rendered. A health monitor configured on the BIG-IP can govern forwarding independently of the SDK. Live readiness, acceptable degradation and aggregate service capacity are decisions for the controller.

### One missing proof

Four T2 devices each receive HTTPS and the redirect in a single deployment. Compare the SDK's response with the host's decision on the same recorded inputs.

| Event | SDK result | Control Offsite example |
|---|---|---|
| Three T2 deployments succeed. West 2 is still running | Wait for that deployment. No T1 step eligible | Inspect the outstanding operation. A passing probe cannot complete it |
| West 2 succeeds and returns its endpoint values | Both T1 steps eligible | West 2 on `10.43.8.22:443` serves the wrong leaf. Seven of eight checks pass. Hold both T1 calls |
| West 2 passes on recheck. East 1's redirect observation has expired | Same four receipts, same eligible T1 steps | Refresh the redirect check at `10.42.8.21:80`. No T2 redeployment |
| All eight service checks pass | T1 remains eligible | Submit T1 against the saved checkpoint |
| Both T1 deployments succeed. West VIP fails an asset request | DNS is eligible | Withhold both DNS calls. Recheck the application path |
| The VIPs pass and both DNS changes succeed | Deployment settled | Verify answers and requests by name, then record rollout completion |

If West 2 had failed to **install** the certificate, the T2 deployment would have failed. A wrong certificate **served** after successful installation leaves the receipt intact. A host that needs to change the configuration requests a repair with its own inputs and revision. A direct caller can proceed as soon as the middle column permits, without producing any of the service observations.

## A later AWS change

The host observes a replacement of East web instance 2. The SDK has been idle. Control Offsite supplies a new scoped observation with `10.42.1.23:8443` replacing `.22:8443`.

1. Match the predicate dependency for East web, including new identities outside the old member list. Reuse valid IDs, names, leases, certificate and policy pins.
2. Ask for the two affected East T2 pool baselines and sufficient dependency and capacity evidence. The desired change adds `.23`, verifies health and then drains `.22` if the required capacity remains. A changed health result can block removal.
3. The host obtains explicit approval for the exact differences and requests execution. The sample policy permits zero automatic removals, even with complete membership evidence. If all other inputs still qualify, expect zero new VIP allocations, zero certificate orders, zero T1 or DNS changes and zero West writes.
4. On an incomplete or denied EC2 read, preserve the last accepted membership. Report the affected scope and evidence needed. A later host invocation can supply the missing facts.
