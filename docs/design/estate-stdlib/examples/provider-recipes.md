# Provider recipe cards

[Interfaces to implement](../provider-api.md) · [Operation contracts](../interfaces.md) · [Stock integrations](../library.md)

These are design examples of the inputs, mappings and results that accompany the stock providers and the public test kit for **every** binding. A customer can implement the entire integration from scratch using the same fixtures. These fragments assume a registered client. The host supplies the registered implementation, grants, authenticated client, deadlines and evidence envelope. Each recipe has one part a customer should be able to replace without changing the others.

## 1. Start with one private pool and no directory

The application asks for HTTPS targets for `commerce/shop-web`. Supply a literal snapshot to the reader for a lab, then change the estate route to a provider with a typed selector. Keep the listener, trust requirements and health gate in the workload. Preserve source-specific identity in the result.

```yaml
need:
  type: "std/endpoints.resolve@1"
  purpose: application-origins
  selector: {schema: service-key@1, namespace: commerce, id: shop-web}
  scope: {site: east, space: east-default}
  family: ipv4
  transport: tcp
  portPolicy: {fixed: 8443}
  expectedCardinality: {min: 2}
literalSnapshot:
  revision: "17"
  members:
    - {sourceEntity: host-1, address: 10.42.1.21}
    - {sourceEntity: host-2, address: 10.42.1.22}
```

An accepted result includes both private sockets, the origin of the port, the snapshot revision and the scope of the list. A readiness test is still needed. With only one member the evidence may be complete and the requirement unsatisfied. Keep both facts in the explanation.

## 2. Substitute different directory implementations

Each row below is an **alternative** mapping of a service key to one typed input. Bind exactly one route for the scope, or declare an explicit multi-source policy. A single-instance query illustrates pinpoint lookup. It cannot alone satisfy a two-member minimum.

```yaml
selectorExamples:
  fqdn:
    owner: origin.shop.internal.
    view: east-private
    vantage: east-services
    types: [A]
    maxAliases: 4
  ec2ById:
    instanceId: i-0123456789abcdef0
    nic: primary
    address: private-primary
    cardinality: exactly-one
  ec2ByName:
    exactName: shop-web-east-a
    state: running
    address: private-primary
    cardinality: exactly-one
  ec2ByTags:
    tags: {Application: shop, Component: web}
    state: running
    address: private-primary
    cardinality: many
  netbox:
    instance: netbox-main
    tenant: commerce
    siteId: "42"
    vrf: shop-east
    serviceIds: ["501", "502"]
    addresses: explicitly-bound
  consul:
    instance: east-directory
    datacentre: east
    namespace: commerce
    service: shop-web
    tags: [production]
    state: passing
    address: service-only
  kubernetes:
    cluster: east-prod
    namespace: commerce
    service: shop-web
    serviceUid: fixture-service-generation-4
    portName: https
    family: ipv4
    conditions: ready-and-nonterminating
    allowedManagers: [approved-endpoint-controller]
```

For EC2 add the approved account, region and VPC from the [site observations](observations.yaml). Expand the NetBox ID list to two scoped queries. For Kubernetes translate the named Service port to the observed slice port. For any source publishing a port require compatibility with the fixed port or an explicit source-provided policy. Never automatically replace the application's port with an unrelated port of the same host.

| Source observation | Normalised result | Consequence |
|---|---|---|
| Two DNS addresses, different TTLs along the alias path | Two sockets with the shortest applicable evidence lifetime | Return expiry to the host |
| Two running instances with the requested exact name | Ambiguous with the two source IDs | Request an ID or a set selector |
| One requested NetBox service lacks permitted address bindings | Gap for that service | No implicit primary-IP substitution |
| Consul omits entries due to caller visibility | Partial with filtering reason | Prevent removal of existing members |
| Two Kubernetes slices repeat an identical backend | One socket with both supporting observations | Count it once. Resolve conflicting readiness explicitly |
| Cluster recreates a Service with the same name | Identity mismatch | Require a newly accepted binding |

**Customer adaptation.** A private directory reader can replace all selector mappings. It receives the service key and site, reads every authorised page under one version, maps each host ID and address to the permitted space and emits the same [endpoint records](../records.md). It returns conflicting rows with their identities. Test it against an inaccessible final page and a valid empty result. No watcher, health daemon or device client belongs in that reader.

## 3. Use NetBox for sites and a separate allocator for addresses

```yaml
siteReader:
  profile: netbox.inventory
  instance: netbox-main
  selection: {tenant: commerce, region: eastern, sites: ["42"]}
  fields: [id, slug, region, status]
  siteMap: {source: "42", canonical: east}
allocator:
  profile: ipam.netbox
  authority: netbox-main
  route: allocator-gateway
  scope: {tenant: commerce, site: east, vrf: public-east, prefixId: 4201}
  allowed: [203.0.113.40, 203.0.113.49]
  markerFields: [allocation_key, owner_id, operation_id, allocation_generation]
  guarantees: [exclusive-space, inspect-by-key]
```

The reader supplies site 42. A crosswalk identifies East. The estate chooses the prefix for the purpose `public-web`. A read of the slot returns proved absence and availability reports one usable address. The approved allocator reserves `203.0.113.40`, records object `735` and supplies the current epoch. The next session uses the saved object and slot. The [full transcript](../reservations.md#worked-allocation-transcript) covers reuse and interruption. An operator can replace the allocator with an internal service and keep the site reader. Migrating a live binding needs explicit proof of authority transfer.

## 4. Keep identity, DNS validation and custody independent

```yaml
bindings:
  incoming: {profile: acme.letsencrypt, environment: staging, accountRef: acme-test}
  ownership: {profile: dns.rfc2136, zone: validation.example.net., view: validation, change: owned-txt}
  originTrust: {profile: artefacts.immutable, ref: trust/platform-ca/r5}
  internalIssuer: {profile: openbao.pki, mount: pki-internal, role: shop-client}
  access: {profile: secrets.openbao-kv2, mount: estate, key: worker/dns, version: 7}
request:
  presentedName: shop.example.com
  issuer: incoming
  challenge: {type: dns-01, route: ownership, requireDelegationProof: true}
  keyCustody: shop-key-owner
  use: public-listener-test
```

This test recipe uses a staging account. Production needs its own approved directory, account, delegation, trust and acceptance proofs. Verify the effective challenge name and authority before preparing the TXT change. An OpenBao secret reader supplies the bound worker's credential under a narrow grant. It never gives the workload the bytes. A separate PKI role can sign a CSR for an origin client certificate when needed. Neither the origin trust bundle nor the staging issuer can stand in for the public production identity.

To use an enterprise CA, substitute an order and inspection provider that accepts the same subject and custody requirements. Store the external request identity. Return a pending state while an operator approves. On resumption verify the issued identity against the original key, requested names and trust policy. A newly issued object still needs a reviewed deployment and served proof.

## 5. Add a customer source of truth with one write owner

A service registry issues the canonical ID, the CMDB retains its own application key, NetBox owns the IP and the deployment store holds the edges. Define an estate mapping from an external key to each destination's owned field. An example mapping follows.

| Input | Read | Conditional update | Conflict rule |
|---|---|---|---|
| Intake key `commerce/shop#1` | Existing canonical subject | Ensure only when new, then attach `svc-048` | Never take a name match as permission to adopt |
| Child `listener/web#1` | Child under `svc-048` | Ensure once, store `svc-901` | Reject same child ID under a different parent |
| CMDB application `912#3` | Current identity link and revision | Add the canonical workload alias if the field is empty and owned | A foreign value holds projection and dependent work |
| IPAM record `735` | Current slot and allocation owner | Owner updates only delegated relationship metadata | A stale epoch blocks the update |
| Native virtual | Authoritative object and association evidence | Install approved attribution where supported, otherwise record a sidecar edge | No takeover from a naming convention |

The mapping service can expose a reverse index for fast lookup. Querying the IP returns the address slot and all listeners sharing it. Querying a service returns its native instances, underlying source keys and evidence revisions. An interrupted CMDB projection is repairable by its original operation and source revision. It cannot justify allocating another ID. The [identity design](../identity.md) defines the durable records and conflict policy.
