# Native onboarding in two estates

[Design index](README.md) · [Portable onboarding definition](examples/onboarding.yaml) · [Estate roles](examples/estates.yaml) · [Baseline assignments](examples/assignment.yaml)

Use the same [CARS evidence model](cars.md#the-comparison-is-functional) as application deployment. Compare common policy, per-member values and peer relationships independently. A completed verify-only assignment requires proof and sends no mutation. Follow [T16](implementation/tasks.md#pilot-3-all-workloads-and-four-estates) for the executable acceptance scope.

**The unit of planning is an onboarding assignment plus an estate.** A template describes a required end state and its checks. Alone it cannot tell the planner which serial number to trust, what to put on a port, which address to acquire, who may save, or who else could be affected. A workload is similarly incomplete until placed.

The platform team owns this independent root. An application can require a baseline or verified capability. It cannot change a licence, install a package or join a device group by adding a listener. The host can present both plans together with separate grants, order and approvals.

## Inputs

| Portable requirement | Estate supplies | Observations must prove |
|---|---|---|
| Target and mode | Assignment selector, inventory IDs, expected hardware or VM incarnation, environment and window | Observed appliance is the selected member. A management address alone is insufficient |
| Initial access | Out-of-band endpoint, trust anchor, approved route, account and credential references | Endpoint and member identity, granted access and bootstrap state |
| Platform | Supported family, builds, modules, dependencies, entitlement, approved artefacts and install policy | Running build, licensed features, installed package versions, provisions and service readiness |
| Management | Name rule, ordered resolver and NTP lists, time zone, AAA, logging and management network policy | Configured values, operational resolver and clock evidence where required, access preserved |
| Network | Attachment roles → concrete ports, trunks, tags, address spaces, route domains, self IPs, MTU, routes, translations and permitted sources | Correct interface identity, route, next hop, reachable return path and absence of forbidden exposure |
| Group | Desired membership, trust roots, sync and failover networks, traffic groups, source of initial sync, writer and receiver rules | Identities, membership, trust, revisions, roles, sync state, effective and saved state |
| Landing area | Folders, partitions, default spaces, principal grants and shared baseline dependencies | Scopes, object ownership, read and write qualifications |
| Readiness | Expected facets, freshness, probe vantage, minimum remaining healthy peers and tolerated disruption | Fresh evidence for each requested capability and failure domain |

The example's `capabilities`, `attachments` and `mode` are assignment parameters supplied by the mapped role. A role is reusable. The actual BIG-IP module choices and levels are a platform policy constrained by edition, licence, resources and observed build. Do not equate an application capability string with a provisioning command.

### Modes

- **Verify** observes an existing installation. Produce readiness or drift with zero changes, including zero allocation effects.
- **Converge** changes only explicitly managed fields on a previously verified target. Omission does not reset unknown settings.
- **Bootstrap** establishes initial trust and explicitly authorised first-contact steps. Obtain the management address and first trusted identity out of band.
- **Replace** binds a new physical incarnation to an approved logical role after isolating the old one. Reprove every device-local value, identify retained group and workload resources, and invalidate old grants. Reuse an address only after a checked handover.

A native onboarding definition is independent of its execution mechanism. Native BIG-IP operations are the initial projection. A Declarative Onboarding document can be a separately qualified baseline bundle with a declared class footprint. Reject overlapping ownership. The design never assumes an engine and native operations have identical restore semantics.

## Same definition, two projections

Take `platform/application-delivery@7`. In the first assignment an existing pair serves East. In the second, a standalone L7 member is added to the global estate.

| Input or output | East pair | Global East L7 member |
|---|---|---|
| Assignment | `pair/platform`, verify | `global/platform/east-l7-1`, converge |
| Physical targets | `east-edge-a` and `east-edge-b` | `east-l7-1` |
| Required roles | Public HTTP/TLS/WAF, private transport | HTTP/TLS/WAF behind T1 |
| First attachment | Public VLAN 101, trunk 1.1 | Handoff VLAN 108, trunk 1.1 |
| Local self addresses | `203.0.113.11` and `203.0.113.12` | `10.42.8.21` |
| Other attachments | Origins and private services | Origins and private services |
| Management | East resolver and clock inventory | Same site purposes, resolved for this member |
| Authority | One common LTM scope and two member-local scopes | One independent target |
| Group action | Verify expected trust, sync domain, writer and both revisions | No peer or sync step |
| Export | Two member proofs and one group proof | One member proof with front-end attachment |

If the public pair lacks WAF, `verify` reports a gap. It never silently provisions it. If the L7 member lacks its handoff VLAN, `converge` can propose that VLAN and the approved local self IP only if the network policy permits it. The later workload still needs evidence for the service listener before advertising the handoff endpoint.

## Ordering and failure

Verify per-self-IP service lockdown against the explicit management and service policy. A permitted self-IP service must have an identified owner and restricted attachment. On handoff VLANs reject management exposure or an ambiguous 443 response. Verify that a service probe reached the intended virtual and verify failed-origin behaviour. Keep fixed self addresses and dynamic VIPs in the same physical conflict accounting domain.

1. **Bootstrap outside the target.** Resolve inventory, trust, clock and recovery credentials through an already available path. Reject a cycle such as needing the device's future DNS to reach its credential service. Plan for loss of the management route and identify the recovery route before disruptive changes.
2. **Inspect first.** Distinguish missing, unreadable and unmanaged. Capture software, hardware, ownership, active traffic, persistence, pending saves, installed extensions and current group state. Check [vendor coverage for the exact build](vendor-catalogue.md#acquiring-defaults-during-onboarding-and-upgrades). Request any missing reference facts through an authorised read. Protect the actual prior state and recovery references.
3. **Determine impact.** Calculate device-wide effects, drains, exclusions with workload writers, dependent service availability and maintenance budget. Acquire the appropriate physical and group conflicts. Avoid a simultaneous disruptive change on all required survivors.
4. **Qualify platform prerequisites.** First-contact password replacement, licensing, provisioning, extension installation, software staging, boot and rollback have distinct effects. Pin build and artefacts. Mark automatic saves, restarts and irreversible steps. A missing qualified operation yields a blocker.
5. **Establish management and network.** Order each attachment before its address and routes. Use the same allocation lifecycle for managed self IPs and logical IDs. Member-local self addresses remain distinct from floating and workload VIPs. Verify management reachability after every risky boundary.
6. **Establish trust and delivery.** Confirm both identities and the expected peer set. Inspect divergent state and unrelated pending changes before selecting an initial sync direction. Require explicit permission to overwrite. Verify independent members individually. A received sync can have its own persistence effect.
7. **Establish tenancy and required shared state.** Bind the permitted folders, default route domains, access and provider-owned platform resources. A separate shared release can depend on this point. Prevent a circular dependency between its prerequisites and the final eligibility gate.
8. **Verify and export.** Check actual running, applied, saved, synchronised and serving facets as required. A successful management call is only one item of evidence. A failed operation protects all possible effects. Inspect the original attempt before recovery.

Readiness is a set of scoped facts.

```text
TargetReadiness = (physicalId, incarnation, baselinePin, assignmentRevision,
                   observedBuild, scope, capabilitiesWithEvidence, gaps,
                   attachmentRefs, observationWindow, validUntil)
AuthorityReadiness = (authorityId, epoch, members, deliveryScope, writer,
                      peerRevisionProofs, servingEvidence, expiry)
```

An estate may attest that a device can host L4 traffic while withholding L7 eligibility. A changed serial, capability, membership, authority epoch or expired proof requires a fresh check for affected consumers. The host chooses when to request it. Releasing an assignment relinquishes management under review. Factory reset, destruction, trust removal, deprovisioning or IP release are separate operations requiring their own proof.

See the [existing baseline design](../layers.md#baseline) and [onboarding exclusion](../execution-contracts.md#exclusion-between-onboarding-and-workload-writers). A planned step is not a claim that the current SDK can execute it on any given build.


## Self addresses and service exposure

Bind the portable `allowService` list through the estate to the self IP's effective BIG-IP `allow-service` policy. In the example the data-plane default is an empty allowlist. Evaluate necessary HA, control and health traffic on its actual interfaces. A site needing such ports must grant them explicitly, limit sources and prove they cannot overlap a workload socket. Keep management access on its verified management path. Before enabling a handoff on a self IP, prove the path reaches the intended virtual server, including when its last backend fails. Block an unqualified overlap. Join every fixed, floating or held address into the [physical collision check](examples/README.md#join-physical-address-occupancy) used by VIP allocation.
