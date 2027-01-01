# Device boundary and future network support

[Design index](README.md) · [Interfaces](interfaces.md) · [Onboarding](onboarding.md)

Every device pack must supply a [functional comparison contract](cars.md#evidence-contract) alongside its projection, including the allowed target-specific differences and evidence for required native states. The SDK cannot certify a pack that can write a setting but cannot establish its required effect.

**BIG-IP is the only initial device target.** External IPAM, inventory, DNS, registry and certificate operations are provider integrations. A firewall, router, switch, cloud route or fabric controller can already matter as a dependency. Its configuration is external evidence in the initial scope. No driver, write support or qualification for another device family is assumed.

## Where the boundary lies

| Portable concept | BIG-IP interpretation | Potential future interpretation |
|---|---|---|
| Physical or virtual device and incarnation | Appliance or tenant instance with an observed identity | Switch chassis, virtual router or firewall instance |
| Configuration authority | One device, a sync domain, a GTM domain or an engine-owned scope | Controller workspace, device-local configuration or routing instance |
| Managed object key | Authority, kind and canonical object reference including full path and parent when applicable | Authority, kind and a typed interface, route, policy or list-entry key |
| Address space and attachment | Route domain, VLAN, self IP, virtual address | VRF, subinterface, bridge domain, overlay segment or cloud subnet |
| Delivery and activation | Running change, policy apply, save and ConfigSync when part of the declared unit | Candidate/commit, publish revision, controller task or replacement |
| Traffic capability | TCP distribution, TLS termination, WAF enforcement or DNS answers | ACL enforcement, routing, switching or translation |
| Verification | Object projection and member revision. Live traffic evidence belongs to a host | Operational route, link, policy hit, reachability or configuration revision |

The planner works with logical requirements and typed projections. A device pack declares the semantics of its own native identifiers, constraints, state transitions and proof. External providers do not parse device paths.

### Common records at this boundary

```text
Target = (inventoryId, incarnation, family, platformRef, capabilities,
          managementAccessRef, failureDomains, attachments)
Authority = (domain, id, epoch, members, configScope, eligibleWriters,
             delivery, serving, conflictDomain, grantRefs)
ResourceKey = (authorityId, kindId, canonicalLocalKey)
LocalKey = (keySchema, typedParts, parent?)
Capability = (namespace, operation, schema, supportedConstraints,
              evidenceRef, versionScope, limits)
Flow = (sourceClass, fromSpace, toService, toSpace, family, protocol,
        ports, direction, translations, requiredProperties)
Projection = (logicalId, targetBinding, key, desiredRef, ownedPaths,
              dependencies, footprint, requiredFacets, inversePolicy)
```

An authority may cover many devices. Several authorities may operate on one device. An appliance replacement can keep a logical role and an address slot, but invalidates physical evidence and writer eligibility. A route domain is one implementation of a scoped address space. A partition or path belongs in typed local key parts only when that family uses it. Keep the existing BIG-IP key encoding and comparators at the adaptor boundary.

Hardware, software build, provisioned features, privileges and available observation methods constrain usable capabilities. A requested property such as `tls.terminate` has independently verifiable semantics. A string label alone cannot prove it. Constraints such as source preservation, path symmetry, no public exposure and exact failure handling may rule out an otherwise capable target.

### Device pack contract

| Operation | Inputs → outputs | Responsibility |
|---|---|---|
| `describe` | Version, family and build evidence → kinds, local key schemas, operations, constraints and required facets | Reject incompatible or unqualified features |
| `normalise_key / compare` | Native identity or two typed projections → canonical key or semantic difference | Define ordering, default, omission and namespace semantics |
| `requirements` | Service or baseline component and context → required capabilities, inputs, graph links and effects | Expose hidden dependencies and unavoidable side effects |
| `project` | Bound component, placements, names, pinned facts → resources, source map and local references | Render exactly the approved target scope |
| `prepare` | Projection, observations, grants and mechanisms → candidate steps, conflict keys, preconditions, inverse or irreversible effect | Make ordering and restoration explicit |
| `qualify` | Candidate, actual build, evidence and authority → permissible mechanisms or blockers | Validate forward, readback and recovery separately |
| `observe / submit / inspect` | Scoped projection or permitted step → observation or attributable receipt | Use the existing adaptor and execution contracts |
| `verify` | Expectations, evidence, coverage and scope → satisfied facets, output proposals or gaps | Preserve uncertainty when device state cannot be proved |

Every projection and preparation must emit the [checked write footprint and verification obligations](admission.md#exact-footprints-and-observable-results), including generated objects, changes to shared attachments, domain replacement, apply, sync and save effects. The planner checks containment, direct and indirect ownership, and continuity before admission. An uncertain narrow footprint requires an authorised broader boundary or a refusal.

These are responsibilities. Pure expansion and comparison belong in the relevant planner and pack. I/O stays in the adaptor and worker. Registration in a language cannot bypass a sealed submit permit. The initial implementation can use the existing BIG-IP types directly behind this boundary. A cross-vendor object database, common CLI language and separate network runtime are outside this proposal.

## A portability test for the design

Consider a private PostgreSQL endpoint reached by web servers in a cloud subnet. The path crosses a switch trunk, a routed boundary, a firewall and an LTM group. The workload requests a private listener for `shop-web` on TCP 5432, source constraints, TLS pass-through and a writable backend. The estate supplies the mapping.

| Edge | Evidence needed in the initial scope | If a future device pack owns it |
|---|---|---|
| Host attachment → segment | Expected segment, port membership and link availability | Independent switch baseline or attachment projection |
| Subnet → service space | VRF mapping, forward path and return reachability | Scoped routing projection and operational route verification |
| Firewall boundary | Allowed source and destination after translation, deny for public paths | Ordered policy projection with consumer and shadowing checks |
| LTM → database | Listener, VLAN/source restrictions, translated return path, pool and writable-primary proof | BIG-IP projection and current execution rules |

If firewall coverage is absent, the LTM plan can explain the missing proof. It cannot grant an exception, log into a router or silently reroute traffic. A future firewall pack would add its own owner, assignment, approval and verified output to this dependency graph. A subsequent LTM plan would consume the same typed proof. No new fields would be required on the Shop workload.

**Design test.** Delete every BIG-IP pack from an offline registry. Inventory, identity, network-space mapping, source selection, pure composition and external provider contracts should still have a meaning. Native rendering should return a precise missing-capability diagnostic. No untyped device command should remain executable.
