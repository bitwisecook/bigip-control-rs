# External workload backends

An application can use endpoints from an external system as BIG-IP pool
members. The application selects the service and port. The estate defines
where the service runs, which provider can reach it and which BIG-IP devices
can send traffic to it.

This page describes the proposed contract. The
[application schema](application-schema.md), [estate definition](estate-definition.md)
and [execution contracts](execution-contracts.md) define the boundaries it uses.

## Ownership

| Part | Responsibility |
| --- | --- |
| Application | Selects one or more endpoint sources for a pool. Sets readiness, minimum capacity, drain and retirement policies. |
| Estate | Defines provider instances, authority scopes, network reachability, address spaces and references to credentials. |
| Provider | Reads the source and reports endpoint identity, address, port and readiness. It can execute separately authorised actions on resources in its authority. |
| Planner and orchestrator | Use a fixed source snapshot for each plan. Order provider operations and BIG-IP changes, with readback and recovery at each boundary. |
| BIG-IP adaptor | Reads and changes the BIG-IP objects that belong to the workload. It reports BIG-IP monitor state and traffic observations separately from provider readiness. |
| Host | Owns provider clients, watches, polling, rate limits and secrets. It supplies snapshots and dispatches approved work. |

### Lifecycle modes

- **Discover.** The external system owns the backends. The workload discovers
  them and reconciles the BIG-IP pool. A change to the pool grants no permission
  to change the external system.
- **Manage.** The workload can also request named provider actions, such as a
  rollout, a capacity change, registration or maintenance. Each action needs
  its own capability, authority and ownership check. An external operator
  can still own the deployment. In that case the workload uses the operator's
  published interface and scope.

A provider can support discovery without supporting management. Two
deployments can use the same service as input. For each external resource or
managed field, define which deployment can change it. Delete a resource only
when the deployment proves ownership and the retirement policy permits it.

## Endpoint sources

| Source | First discovery input | Example action with separate authority |
| --- | --- | --- |
| AWS | A named Cloud Map service, scoped to an account, region and namespace. A bounded or health-filtered result cannot prove complete membership. | Register an owned instance or change capacity through a separate AWS controller. |
| Kubernetes | All EndpointSlices for a named Service and port in one cluster. Evaluate ready, serving and terminating as separate conditions. | Request a change through a scoped rollout controller. |
| Docker | Labelled containers on an approved engine and network. Select an explicitly published host port or a container address reachable from the serving BIG-IP. | Start or retire a container owned by the deployment through the host integration. |
| Consul | Service instances and health results in one datacentre and namespace. A result filtered by access policy cannot prove absence. | Change maintenance state for an owned registration. |
| DNS | A name and resolver view for A or AAAA records, or an SRV service name. Use the configured service port for address records and the record port for SRV. | Publish or retire an exact owned record set through the zone provider. |
| Custom | A versioned provider that emits the same observation contract. | A declared action with a scoped target and a defined readback. |

See [AWS Cloud Map discovery](https://docs.aws.amazon.com/cloud-map/latest/api/API_DiscoverInstances.html),
[Kubernetes EndpointSlices](https://kubernetes.io/docs/concepts/services-networking/endpoint-slices/),
[Docker port publishing](https://docs.docker.com/engine/network/port-publishing/)
and the [Consul Health API](https://developer.hashicorp.com/consul/api-docs/health).

Use the same application reference and provider contract for each SDK
language. Native, AS3, iApp, iApp LX and declared workloads use the appropriate
owner for the pool. For example, an AS3-owned pool changes through the
declaration. If the owner cannot express a required member change or drain,
report the missing capability before apply.

## Resolve members with DNS

Resolve DNS in the host or provider and use explicit IP address and port
members on BIG-IP. This is the default for DNS-backed pools. The controller
owns discovery and membership reconciliation. The device continues to run
its configured pool monitors and serve traffic from the last verified
membership if the controller or resolver is unavailable.

The application specifies a DNS name and record types. The estate selects
the resolver view and traffic address space. Use the same view that
represents the BIG-IP serving network. A public answer and an internal
answer for the same name can represent different backends.

For A and AAAA, use the configured service port. For SRV, resolve each
target to eligible addresses and keep its port, priority and weight as
separate fields. A policy can translate SRV priority and weight to the
BIG-IP writer's capabilities. Without a qualified mapping, report the gap
before apply. A target of `.` marks the service as unavailable. DNS
observations alone do not prove instance identity or health. Where address
reuse matters, require identity from a separate source.

Keep the observed record sets, lookup time and remaining TTL. For an alias
chain or SRV target, expire the derived endpoint at the earliest expiry of
its dependencies. Refresh before expiry where possible. If a target lookup
fails or a resolver gives a partial or stale answer, hold membership changes.
Treat a negative answer for one type separately from a missing name. Accept
an empty set for retirement only when the configured DNS view can establish
absence for the entire query scope and the workload permits it. A timeout,
server failure or refused query cannot supply that evidence.

Share DNS lookups across pools with the same resolver view, address space
and query. Keep caches separate between tenants and resolver views. Limit
queries in flight, spread refreshes over time within the TTL, and merge
compatible changes into bounded checked transactions. Compare the effective
pool membership with the last verified state. A TTL refresh or DNS answer
reordering alone produces no device write. Keep unchanged member identities
stable, and apply the configured drain and rate limits when membership
changes.

Each pool has one membership owner. Use native BIG-IP FQDN members only
when the workload explicitly chooses that mode and the writer supports it.
The SDK does not reconcile the generated members of a native FQDN pool.
Keep discovered endpoint names independent of the public record the same
workload controls. Validate dependencies so publishing the service cannot
feed its own pool.

See [SRV records](https://www.rfc-editor.org/rfc/rfc2782) and
[negative DNS caching](https://www.rfc-editor.org/rfc/rfc2308).

## Publish managed DNS records

Treat DNS publication as a separate provider action. The estate identifies
the zone, the view and the scoped writer. The workload specifies the owner
name, record type, desired values, TTL and any routing policy. The owner
claim and expected prior record set apply only to that scope. A provider can
use a zone service such as Route 53. BIG-IP DNS (GTM) uses its existing
separate DNS authority and execution path.

Verify the target and required BIG-IP health before publishing. Retain the
provider change ID, verify the expected record set at the authority and
observe the client-facing resolver view when the release requires it.
Authoritative confirmation and recursive cache visibility are separate
observations. Allow time for clients that still cache the old record before
retiring its backend. Use the same checked publication and verification
path for rollback. See [Route 53 change status](https://docs.aws.amazon.com/Route53/latest/APIReference/API_GetChange.html).

## Snapshot and plan

The provider snapshot contains its authority, selector, source revision,
observation time, freshness limit and completeness. Each endpoint has a
stable identity, a traffic address space, an address, a port, a protocol,
readiness and location. Use provider identity to tell a replacement apart
from the old endpoint, even if it reuses the same address.

Validate reachability from the serving BIG-IP traffic network. The
management network can reach a provider even when the BIG-IP data plane
cannot reach its endpoints. Keep provider readiness, BIG-IP monitor state and
traffic observations as separate facts. The rollout policy decides which
checks must pass before a member can receive traffic.

Include the material source revision and selection in the plan digest. Treat
a changed input that affects the plan as a reason to qualify it again.
On a stale, incomplete or unavailable snapshot, hold changes that depend on
that source and report the reason. Keep its last verified members. Independent
changes can proceed only when the controller can still verify the pool's
ownership and capacity constraints. Configured BIG-IP monitors continue
their normal work. An empty set can cause retirement only if the provider
proves scope completeness and the policy permits it.
Reject ambiguous physical member mappings, including conflicting uses of the
same address, port and route domain.

## Keep a pool current

Run a long-lived controller in the workload host. It can start with one
pool and one source. Use the same controller for DNS, AWS, Kubernetes,
Docker, Consul, static entries and custom providers. The controller reads
source snapshots and keeps the pool's direct IP address and port members
current through the checked BIG-IP adaptor.

1. On start or restart, load the workload, its last verified membership and
   any unfinished run. Read each source and the actual BIG-IP pool. Settle
   an unfinished write before submitting another.
2. Watch sources that support change events and poll the others. Schedule
   periodic full reads for all sources to recover after missed events and
   detect BIG-IP drift. Coalesce events for the same pool.
3. Form the desired set from all eligible sources and the static entries.
   Keep the source identities for each address, port and route domain. If
   two sources supply the same member with the same settings, use one
   BIG-IP member and keep both source references. If the settings conflict,
   report the conflict before writes.
4. Compare the desired set with the actual pool. Plan only the required adds,
   changes, drains and removals. A missing or stale source cannot drop its
   previously verified members. A member can retire only when no source
   still claims it and the controller has complete evidence from the sources
   that previously claimed it. The controller leaves members outside its
   ownership scope in place and reports overlapping claims.
5. Apply a bounded batch under the pool's existing ownership and execution
   guard. Verify the resulting membership and record the applied revisions.
   If a newer source revision arrives during the run, settle the run and
   reconcile again from the current observations.

For example, one checkout pool can use Kubernetes pod addresses and Consul
service addresses together. When Kubernetes adds a ready pod, the controller
adds the corresponding IP and port. When Consul stops reporting a shared
address, the member stays in the pool if Kubernetes still claims it. If the
Consul read fails, the controller reports stale source evidence and leaves
the Consul members in place. BIG-IP continues its configured health checks.

Expose status per pool and per source. Include the last successful source
read, last applied source revision, pending membership changes, drift,
drains and held operations. Keep preview available for the same inputs so an
operator can see a proposed change without applying it.

## Replace a backend

This sequence starts with a workload that has authority to request external
changes. In discover mode the provider publishes observations and the
orchestrator starts from the new endpoint.

```mermaid
sequenceDiagram
    participant H as Workload host
    participant P as External provider
    participant O as Orchestrator
    participant B as BIG-IP adaptor
    H->>O: Submit approved replacement plan
    O->>P: Request the scoped backend change
    P-->>O: Return operation ID and readiness evidence
    O->>B: Add and verify the new pool member
    B-->>O: Report monitor state and capacity
    O->>B: Drain the old member using the workload policy
    B-->>O: Report drain evidence
    O->>B: Remove and verify the old pool member
    O->>P: Retire the old backend if authorised
    P-->>O: Report the verified final state
```

Record intent before each dispatch. Store provider operation IDs and BIG-IP
receipts separately. A lost reply requires reconciliation against the
provider or device before another write. The replacement and retirement steps
are separate, so a failed capacity or readiness check does not remove a working
backend. Use the qualified drain operation. If active traffic, persistence or
the drain state is unknown, apply the configured hold policy.

Define recovery for each provider action. When an old instance is gone,
rollback can require a replacement instance and new health evidence.
Restoring the previous pool configuration does not establish that the old
endpoint is available.

## First implementation

1. Add an estate provider reference and an application pool source. Resolve a
   fixture snapshot through the existing planner and preview one native LTM
   pool. Test stable identity, topology, readiness, stale and incomplete
   snapshots, identity replacement and ownership conflict.
2. Run the continuous controller against two fixture sources and one native
   LTM pool. Verify deduplication, per-source retention, scheduler recovery,
   drift repair, and checked update and drain. Add a Kubernetes
   EndpointSlice reader outside the core and prove membership and monitor
   state on an isolated estate. Include source unavailability and a rollout
   that would reduce capacity below the configured limit.
3. Add DNS, AWS, Docker and Consul readers against the same snapshot
   contract. Qualify complete, known empty and partial or denied results.
   For DNS, test split views, SRV dependencies, TTL expiry and failed
   lookups. Use a fixture with many pools sharing a name, unchanged and
   reordered answers, and a burst of member changes. Record query and
   device write counts, maximum concurrent work and time to converge.
   Test record publication separately with provider and client view
   verification.
4. Add one managed Kubernetes rollout with durable provider and BIG-IP
   evidence. Test missed replies, recovery after restart and a failed drain.
   Qualify additional provider actions and workload writers separately.
5. Expose the common types in the native bindings. Give support tools a path
   from application and pool member to source endpoint, separate provider
   and BIG-IP health, and the run that changed membership.

See also [host reconciliation](reconciliation.md#external-controller-integration).
