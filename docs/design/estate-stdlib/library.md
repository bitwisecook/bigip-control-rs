# Standard library catalogue

[Design index](README.md) · [Customer interfaces](provider-api.md) · [Operation inventory](interfaces.md) · [Binding requirements](bindings.md)

The [delivery batches](implementation/extensions.md#delivery-batches) give an implementation and failure test for each family. Begin with the [standalone pair](implementation/driver.md#one-pair-from-an-empty-start). A stock provider has exactly the same consistency and recovery obligations as customer code.

**All entries are proposed.** “Stock” means an optional, installable Rust implementation usable through the supported bindings. Each language also lets a customer implement a provider from scratch, using the [public authoring contract](bindings.md) and editable native examples. A recipe combines those implementations. An extension example demonstrates a customer-specific mapping where there is no universal provider. Capability qualification is per operation, version, deployment mode and language.

## What to ship

The public interface is the unit of qualification. The **stock** column supplies reusable functions or providers. The **examples** column shows how to compose them or extend a source. The large Shop deployment, shared registry, allocator gateway, maintenance service, multi-site placement and observability pipeline are examples. They do not become prerequisites for using an individual function.

| Family | Stock functions and integrations | Configurable examples and later extensions |
|---|---|---|
| Definitions | Validation, composition, pin resolution, constraints, provenance, source maps and redaction | Customer component types, policy fragments and typed constructors |
| Source input | Explicit values, versioned local documents, host snapshots, immutable references, bounded pages and joins | Git commit reader, CMDB, service directory and custom inventory gateway |
| Inventory | Static items, NetBox sites, devices, interfaces, prefixes, VRFs, VLANs and service mapping | Site-code crosswalk, VPC mapping, racks, tenancy and chassis limits |
| [Observed inventory](inventory.md) | Supplied captured, saved and running views, scoped pagination, exact lookup and coverage checks | Archive metadata service, historical comparison, host-managed refresh and publication |
| Vendor objects | [Versioned lookup and explanation](vendor-catalogue.md), offline reference facts, scoped observations and effective settings | Compare a planned upgrade, map a local profile to an approved parent, show affected consumers |
| Identity and naming | Supplied IDs, local durable registry profile, deterministic namespace recipe, parent/child issuance, aliases, forward and reverse lookups, format and preserve-existing rules | HTTP registry reference service contract, customer parsers and recognisers |
| Capacity | Fixed, borrowed, local exclusive range, NetBox IPAM, held and committed allocations, accounting and recovery | Enterprise IPAM and quota gateways, Infoblox network views, cloud private IP assignments |
| Endpoint discovery | Literal addresses, DNS A/AAAA and SRV, AWS target groups, EC2 and Cloud Map, NetBox, Consul Health, Kubernetes EndpointSlices, Docker, supplied service directory, verified output sets | Autoscaling group membership, Azure and Google Cloud equivalents |
| DNS | Scoped resolution, supplied authoritative state, RFC 2136 changes, delegated publication, challenge TXT changes, BIG-IP DNS projection | Managed DNS APIs by zone and view, delegated record custody |
| TLS and trust | Imported material, CSR handoff, generic ACME, Let's Encrypt presets, private ACME including step-ca, OpenBao PKI, trust bundles | AWS Private CA, enterprise certificate broker and Microsoft CA gateway profiles |
| Secrets | Worker-only handles, supplied resolver, OpenBao KV v2, version checks, lease contract | Hardware-backed key handles, cloud vaults and customer brokers |
| Time | Supplied UTC samples, clock quality checks, monotonic budgets, fixture time, NTP inventory and readiness | Trusted time or maintenance-window service |
| Estate functions | HA pair, standalone, GTM, per-site and spread selection, capacity ranking, traffic graphs, route checks and typed fan-in | Anycast, several administrative domains, custom placement constraints |
| Sharing and onboarding | Typed value and template exports, installed resource proofs, group projection, bootstrap and verify recipes, management DNS/NTP, network and group inputs | Customer baselines, access packs, extension and software policies |
| Evidence and operations | Plan explanations, scoped diagnostics, selection and impact indexes, probe contracts, audit projections, recovery records and fixture providers | Host work queues, external log, audit, trace, CMDB and ticket sinks |

A profile names the available subset of a family. A small installation can use fixed addresses, literals, imported certificates, estate items and an existing HA group. It has no need for a registry server, Kubernetes, an event stream or a separate controller. A live external change still requires recoverable state. A hybrid site can replace one source at a time. A large estate can route the same operation to different regional workers, use pinned inventory slices and reserve against shared capacity domains.

### Functions to expose directly

| Function | Inputs → result |
|---|---|
| `scope.map` | Foreign IDs, explicit crosswalk and expected incarnation → canonical site, space and authority or ambiguity |
| `inventory.join` | Typed records, join keys, field authorities and coverage → indexed snapshot with per-field provenance |
| `placement.eligible / spread / rank` | Demands, exclusions, prior placements, budget and failure domains → candidates, scores and reasons |
| `network.path` | Pinned graph, flow, source and destination spaces → forward and reverse paths with translation and gaps |
| `capacity.account` | Physical domains, committed use, unexpired holds, overlap and failover policy → remaining units and deficits |
| `identity.format / naming.render` | Scoped identity and placement, formats and protected bindings → name proposal and trace |
| `compose.bind / overlay` | Typed values, slot schema or edit list and permissions → effective settings with origins |
| `endpoints.normalise / combine / diff` | Supplied observations, family, port mapping, source authority and membership policy → sorted set, exclusions and candidate changes |
| `outputs.group / require` | Accepted records, join keys, required producers, distinctness and thresholds → projection or missing evidence |
| `time.qualify / evidence.require` | Samples, uncertainty, freshness, target and facets → satisfied predicates and deadlines |
| `impact.select` | Changed keys and selector domains, pinned dependency index → affected assignments or bounded rescan request |

All pure helpers take explicit inputs. Where a helper needs information, return a question. Authority, conflict detection, supported operation checks, approval and grant validation are invariant under replacement of a helper.

### Dependency recipes

Supply the dependency rule for deployment and a separate recipe for controllers. A customer can implement just the [relationship reader](provider-api.md#small-domain-interfaces) with the stock deployment rule. Service tests are optional host integrations.

| Rule | Behaviour and example |
|---|---|
| `std/path-dependencies@1` | Expand the selected traffic paths, actual use of shared exports, next hops, caller paths and publication targets. Join each role to the sealed placements. Emit provider-to-consumer edges and any additional estate groups. For direct exposure on a pair the listener feeds the DNS owner directly |
| `std/service-checks@1` (host example) | Combine rollout policy, protocol, attachment, HA mode and security settings to recommend service probes. One successful device deployment can produce a redirect and HTTPS listener that the host tests separately |

**Customer example.** The network team keeps release groups in an internal service. Register a reader for `dependencies.lookup` under the purpose `change-domains`. Bind the purpose to that service in the estate. In the [four-tier definition](examples/four-tier.yaml) change the `domains` lookup to the following form under a new estate revision.

```yaml
domains:
  via: change-domains
  read: dependencies.lookup
  relation: release-group
  from: selected-sites
  cardinality: exactly-one-per-site
```

The reader maps the site's canonical ID and incarnation to the external directory, pages the authorised scope, returns one group relationship per site and declares the revision and coverage it actually observed. Run the same [two-site cases](examples/README.md#same-estate-different-lookup) against this reader and the inventory reader. Equivalent facts must produce equivalent waits with different source attribution. Dropping West from the final page must hold the join.

### Selecting the path and its checks by lookup

A different estate offers two approved paths for the same HTTPS service. Some sites publish an LTM pair directly. Others use a separate ingress group and a pool of application devices. This fragment belongs to the estate's `spec`. Its role definitions, delivery policy import and provider grants are supplied separately. The first document is an estate fragment. The second is a separate controller configuration. A user can implement either rule from scratch in any binding.

```yaml
bindings:
  site-design: network-directory
paths:
  direct: [edge, workload-http-origins]
  layered: [ingress, application, workload-http-origins]
dependencies:
  policy: {import: delivery}
  resolve: customer/select-site-path@1
  lookups:
    layout: {via: site-design, read: dependencies.lookup, relation: public-path, from: selected-sites, cardinality: exactly-one-per-site}
---
hostRollout:
  bindings: {service-tests: monitoring-directory}
  checks: customer/select-service-checks@2
  lookups:
    probes: {via: service-tests, read: dependencies.lookup, relation: test-profile, from: selected-paths, cardinality: exactly-one-per-path}
```

The first rule keys the layout query by site, space and exposure class. Its result selects an allowed path. After deployment planning the host can use that path, site and protocol to select an approved probe profile. The SDK does not query the monitoring directory. Bind the profile's version, allowed source network, checks and signer to the gate. The profile describes which test to run. The assigned observer must return a fresh result for the actual target and revision.

| Recorded relationship answers | Example controller rollout for the same listener |
|---|---|
| East → `direct`, East direct HTTPS → `edge-check@4` | Verify origins and shared controls, install the edge VIP, verify the pair and send an HTTPS request from the client network. Only then change that site's service DNS |
| West → `layered`, West layered HTTPS → `handoff-and-edge@2` | Verify origins and shared controls, install on the selected application devices, prove every handoff from the ingress attachment, install ingress, verify client-side service, then qualify the destination for DNS |
| Site unknown, two layouts returned, unsupported profile or no eligible probe worker | Report the exact missing or conflicting input. Never infer a direct path or accept a weaker test |

If both sites serve one global record, its publication rule can still require both VIPs. A customer requiring an inspection hop can add that role to an approved path and require externally verified transit and return evidence. In the initial BIG-IP scope an external firewall remains under its own owner.

## NetBox inventory and IPAM

**Inventory profile.** Bind an instance, tenant visibility, selected sites, filters, field mappings and source incarnation. Read sites by native ID, retain slug as an alias, map region and site groups to separate dimensions. Join devices to sites and interfaces by IDs. Project VLANs, prefixes, VRFs and service addresses into estate records. Resolve the estate's own site and address-space IDs through a versioned crosswalk. A VRF ID, a BIG-IP route domain and a VPC ID may represent related scopes but are never interchangeable by number.

Retain per-item revisions and scan coverage. Page through the full authorised scope. Where the source cannot pin a multi-page snapshot, declare its consistency and require an appropriate reread or host snapshot before destructive inference. Check that the selected token can see the required scope. See [NetBox sites](https://netbox.readthedocs.io/en/stable/models/dcim/site/), [VRFs](https://netbox.readthedocs.io/en/stable/models/ipam/vrf/) and the [REST API](https://netbox.readthedocs.io/en/stable/integrations/rest-api/).

**Address profile.** Supply the exact instance, tenant, prefix or range, VRF or global table, family, purpose, usable bounds, exclusions, owner fields, lifecycle mapping and exclusivity mechanism. A suggested mapping follows.

| Operation | NetBox mapping | Safety condition |
|---|---|---|
| Lookup | Exact IP object ID and a search by the configured allocation marker | Compare current object, generation, owner, space and address. Require a unique response |
| Availability | Scoped prefix or range availability plus exclusions | Count usable addresses under the declared policy. A page limit cannot prove exhaustion |
| Reserve exact | Conditional exclusive creation at the requested address through a qualified path | All competing writers must respect uniqueness and the allocation key |
| Reserve next | Create through the selected available-IPs operation | Validate returned bounds and tenant. Never assume a preceding list reserved the first result |
| Inspect | Correlate record, operation marker and gateway intent | Zero matches after a timeout may still be unknown. Multiple matches are a conflict |
| Commit | Verify durable record and apply an owned status change when configured | Compare owner and expected record revision. Record the new evidence |
| Renew | Only where the configured allocator actually supports a timed hold | Plain durable records do not imply a lease protocol |
| Release | Checked owner-specific status change or exact removal under exclusion | Require last-use proof, generation check and postcondition readback |

Suggested [custom fields](https://netbox.readthedocs.io/en/stable/features/customization/) are `allocation_key`, `owner_id`, `operation_id` and `allocation_generation`. Store opaque references where names are sensitive. These are customer-configured fields. A marker supports correlation, and does not by itself guarantee uniqueness or atomicity. A status named “reserved” needs a verified operational meaning for this deployment.

The [available-IPs interface](https://github.com/netbox-community/pynetbox/blob/main/pynetbox/models/ipam.py) supports listing and creation. Qualify the exact server version and concurrency behaviour. Where supported, NetBox documents conditional PATCH and PUT with [ETag and If-Match](https://netbox.readthedocs.io/en/stable/integrations/rest-api/#concurrent-update-protection). Do not infer conditional create, conditional delete or deduplication from that. If guarantees are insufficient, use a shared allocator gateway which excludes other writers or expose lookup and proposals only. The gateway must still inspect lost replies from its own downstream request.

## Endpoint sources

Exercise the reader contract first against DNS, EndpointSlices, AWS target groups and Consul. They require different TTL, identity, paging, health and visibility semantics. Then qualify richer EC2, NetBox and Cloud Map selections. These priorities describe a proposed pilot. The same portable authoring requirement applies to every family.

```text
EndpointQuery<S> = (selector: S, scope, family, transport, portPolicy,
                    allowedSpaces, readinessPolicy, expectedCardinality)
Endpoint = (sourceEntity, incarnation?, attachment?, space, address, port,
            transport, site?, zone?, health, lifecycle, weight?, evidenceRef)
EndpointSet = (members, exclusions)
EndpointResult = Reading<EndpointSet>
```

Keep source entity identity separate from physical socket identity. A changed AWS address can keep an instance ID. A reused IP can belong to a different machine. Normalise address families and port ranges. Do not lose IPv6 scope or BIG-IP route-domain information. Reject broadcast, unspecified, loopback, link-local or otherwise disallowed destinations unless the scoped policy explicitly supports them. Validate translated reachability from the selected consumer.

| Profile | User supplies | Implementation and failure cases |
|---|---|---|
| Literal | Typed addresses, space, port and protocol | Validate at authoring, sort canonically, prove reachability separately. A removed literal requires a new desired revision |
| FQDN | Absolute name, resolver binding, view, family, port, vantage and alias limits | Follow bounded CNAMEs, detect loops, collect A/AAAA, use the limiting TTL and policy freshness. Preserve negative answer evidence separately from transport failure |
| SRV | Service name, protocol, target resolver policy and priority handling | Resolve targets with their ports and retain priority and weight. Require an explicit compatible reduction before mapping into pool semantics |
| EC2 | Account, region, VPC, ID, exact `Name` or tags, instance state, interface/address policy and port | Check actual account and region. Page results where applicable. For one-ID or one-name lookup require exactly one eligible identity. For set selection keep all matches. Reject ambiguous NICs and unintended public addresses |
| AWS target group | Account, region, group ARN, target type, zone and permitted port policy | Use [DescribeTargetHealth](https://docs.aws.amazon.com/elasticloadbalancing/latest/APIReference/API_DescribeTargetHealth.html). Interpret [target IDs](https://docs.aws.amazon.com/elasticloadbalancing/latest/APIReference/API_TargetDescription.html) by type. Resolve instance IDs through an approved address reader. Validate IP targets in the selected space. Reject unsupported target types. Preserve registration, health and drain separately. A filtered subset cannot authorise removal |
| AWS Cloud Map | Account, region, namespace, service, attribute and health filters | Keep provider instance identity and declared traffic port. A bounded or health-filtered result cannot prove complete membership. See the [backend contract](../external-backends.md#endpoint-sources) |
| Docker | Approved engine, labels, network and port interpretation | Select the explicitly published host socket or reachable container interface. Port mapping must resolve from the serving network. Engine access is delegated by the host |
| NetBox | Instance, tenant, site, service or device selector, VRF, address policy and port | Follow the [service](https://netbox.readthedocs.io/en/stable/models/ipam/service/) to its permitted addresses. Require explicit fallback when unbound. Retain the service and address IDs. Registration alone says nothing about readiness |
| Consul | Instance, datacentre, namespace or partition where supported, service, tags, health and address policy | Read [service health](https://developer.hashicorp.com/consul/api-docs/health). Bind service ID to node and scope. Use service address or explicit permitted node fallback. Record health, index and ACL filtering. A filtered list is partial |
| Kubernetes | Cluster identity, namespace, Service UID, port name, transport, family and endpoint policy | List the matching [EndpointSlices](https://kubernetes.io/docs/concepts/services-networking/endpoint-slices/), check association to the intended service and permitted managers, map the slice port, reconcile duplicates and handle ready, serving and terminating separately |
| Customer directory | Stable service ID and namespace, environment, site and selector | Implement the same typed result. Expose ambiguous identities, partial visibility and source health explicitly |
| Verified step outputs | Producer set, placement revision, site, handoff space, port, evidence contract | Use the [T2 join](planning.md#t2-selection-and-t1-pool-construction). A self address without a verified service is ineligible |

[EC2 DescribeInstances](https://docs.aws.amazon.com/AWSEC2/latest/APIReference/API_DescribeInstances.html) has eventual consistency. A complete walk of returned pages is not proof of an instantaneous snapshot. Use an explicit stabilisation policy for removal, such as a second independent observation supplied later by the host. A running state does not establish application health. Pin private address selection, including ENI identity when relevant.

For Kubernetes, retain the list resource version and [continuation semantics](https://kubernetes.io/docs/reference/using-api/api-concepts/). A recreated Service with the same name is a new subject. Handle unknown conditions and `publishNotReadyAddresses` explicitly. A terminating endpoint can justify a drain of known connections under policy. An unsupported address type or conflicting duplicate is a gap. Host-owned watches and list recovery remain outside the SDK.

### Combining and changing pools

A recipe chooses one source, a union of declared partitions, a typed intersection or explicit authoritative precedence by field. It names who owns the port, health and weight. Never invent a priority from arrival order. Repeat observations of an identical physical socket count once, retaining every supporting identity. Conflicting metadata requires an explicit rule.

| Observation | Result |
|---|---|
| Complete, adequate and unchanged | No member edit. Refresh evidence when requested |
| Complete, verified new set | Prepare additions, verify required healthy capacity, gate exposure and drain removals under the chosen policy |
| Complete empty | Apply explicit empty-set policy. Default hold. Intentional removal needs approval and availability checks |
| Partial, denied, expired, unknown, inconsistent | Preserve the prior accepted set and block dependent changes. A new service cannot activate from it |
| Too many removals, unexpected public address or wrong space | Explain exclusions and hold for review |
| Health degraded despite unchanged membership | Return verification failure. Membership and health have different authorities |

The previous accepted configuration is a preservation target. Its continued existence does not prove it healthy. A host may choose to submit a separate authorised mitigation. No source adapter starts background updates.

Apply the [external backend rules](../external-backends.md#keep-a-pool-current) to multi-source pools. Keep a member while any authoritative source still claims it. Require complete evidence from former claimants before removing it. Leave entries outside the owner's scope alone. An explicitly device-managed FQDN pool has a different membership owner. Do not mix host-resolved updates with device-generated members.

## DNS, certificate and secret profiles

**DNS** has separate resolver, authoritative reader, writer and verification roles. An RRset key includes authority, zone, view, owner and record type. Scope credentials separately for public service records, private names and validation TXT records. Use a provider's conflict mechanism or [DNS UPDATE prerequisites](https://www.rfc-editor.org/rfc/rfc2136.html) where applicable. Preserve foreign records. Check the actual authoritative answer and intended resolver vantage. Acknowledgement, authoritative propagation and cached client convergence are separate events. Account for prior TTLs and live connections before teardown.

**Imported certificate.** Resolve `shared-certificates` and `commerce/webshop` to a versioned chain, public identity and key handle. Check the names, intended use, validity interval, key match, chain policy, custody and target import mechanism. Pin the version. An installed shared profile has the separate release proof described in [composition](definitions.md#two-standard-ways-to-compose-settings).

**ACME with DNS-01.** Provide a generic [ACME](https://www.rfc-editor.org/rfc/rfc8555.html) client and presets for Let's Encrypt staging and production and a configured [step-ca ACME provisioner](https://smallstep.com/docs/step-ca/provisioners/). The operator supplies directory, account, trust, authorised names, key policy and challenge-zone routing.

1. Look up an existing acceptable certificate and pending order before requesting another. Scope the binding by application or shared owner, permitted names, key purpose, issuer and generation.
2. Prepare a key and CSR through the authorised custodian. Approve the exact order scope. Record the operation before sending. Save the account and order identity. If the order URL is lost and the provider cannot attribute the operation, return uncertainty.
3. For each required [DNS-01 challenge](https://letsencrypt.org/docs/challenge-types/), follow the approved delegation to its effective authority. Add only the owned TXT value. Preserve simultaneous challenges. Verify propagation before submitting validation.
4. Return pending status or the next eligible inspection time to the caller. Inspect the same order, finalise with the bound CSR, retrieve and validate the issued chain. Clean up only the owned challenge after the appropriate terminal proof.
5. Produce a new immutable certificate version. Preview install, attach and activate as separate device actions where supported. Verify the served leaf, SNI selection, chain and intended application path from each required vantage. Preserve the old working version through rollback.
6. Report expiry and renewal guidance. A host decides whether and when to start a new order. Revocation has a distinct approval, scope and irreversible effect.

**Other CAs.** The CSR handoff profile supports an asynchronous human or enterprise approval path. Correlate the returned certificate to the saved CSR, subject and policy. [OpenBao PKI](https://openbao.org/docs/secrets/pki/rotation-primitives/) can use a role-bound signing flow. For an [AWS Private CA request](https://docs.aws.amazon.com/privateca/latest/APIReference/API_IssueCertificate.html), bind the CA and request identity and retain the [returned certificate ARN](https://docs.aws.amazon.com/privateca/latest/APIReference/API_GetCertificate.html). Respect provider-specific correlation periods. Never infer indefinite idempotence. A Microsoft CA or other broker can implement the same order, pending, inspection and issued states.

**Secrets.** Describe exact versions independently of access to bytes. Resolve only in a worker for a bound recipient and purpose. [OpenBao KV v2](https://openbao.org/docs/secrets/kv/kv-v2/) is the versioned example. A reference to “latest” must become a concrete pin before approval where the material determines behaviour. Distinguish a renewable worker login from the actual application material. A missing pinned secret stops use. Keep credentials, TXT challenge contents when sensitive, key bytes, private provider replies and secret-derived diagnostics out of ordinary receipts. Use the existing [secret contracts](../secrets.md).

**Time.** Use a supplied UTC interval for validity, the store clock for claim expiry and a local monotonic budget for call duration. If clock error could put a certificate, grant or hold outside its valid period, require better evidence. A configured NTP server list is baseline intent. Its existence does not establish synchronisation.

## Packaging and support levels

Offer small imports per capability so a DNS user need not install the cloud clients. Supply a fixture profile, an editable provider source, dependency and credential instructions, sample estate bindings, success and refusal transcripts and a live qualification checklist. A vendor SDK may handle transport and authentication. The selected implementation owns query selection, paging, normalisation, coverage, receipt mapping and failure semantics. A customer implementation may replace the whole stock path.

Track each operation as **design**, **fixture**, **installed**, **connected read**, **qualified effect** and **qualified recovery** with exact scope. A provider can legitimately be read-only for a particular version. Reference integrations that require customer-specific APIs must say what needs replacing. Full language support is assessed [independently](bindings.md).
