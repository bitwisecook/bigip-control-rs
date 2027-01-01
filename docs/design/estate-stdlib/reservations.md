# Capacity, reservations and recovery

[Design index](README.md) · [Identity](identity.md) · [NetBox profile](library.md#netbox-inventory-and-ipam)

The workload, onboarding or shared definition declares a continuing need. The estate chooses whether it is satisfied by a borrowed value, an existing owned binding or new allocation. This decision happens on each invocation. A user should never have to edit `allocate` into `lookup` after the first deployment.

## Three different records

| Record | Lifetime | Purpose |
|---|---|---|
| Observation and output cache | One immutable input generation or admitted run | Deduplicate questions and let later steps consume one verified answer |
| Durable binding and effect history | Across runs, including cancellation, replacement and rollback | Remember the logical need, the selected authority, provider record and any unresolved effect |
| Allocator's own record | According to the allocator's current lifecycle | Prove control of the physical resource, epoch, effective value and expiry |

A process can discard its cache. A new process must still be able to locate the same resource. An execution journal can implement binding storage if the host preserves the required keys and history across runs. A completed-run log that can be discarded is insufficient.

### Slot and conflict domain

```text
Slot = (deploymentKey, rootIncarnation, stableSubjectOrSharingKey,
        resourceClass, purpose, locality, allocationSpace, familyOrUnit)
AllocationRef = (authorityId, sourceIncarnation, recordId, recordGeneration)
Binding = (slot, generation, disposition, allocationRef?, effectiveValue?,
           providerOwner, epoch?, revision?, expiry?, lifecycle, operationRefs,
           consumers, retainedBy, bindingVersion)
Proposal = (slot, pool, Exact(value) | Next(constraints), units,
            availabilityEvidence, expectedState, holdPolicy, conflictKeys)
```

An address slot deliberately omits the current writer, run, chosen adapter version and port. It includes stable locality only where the address must be distinct. Two ports can share one VIP. A second site normally needs a second VIP. Explicit anycast uses a common allocation scope with a consumer edge for each site. A T2 interface address is a member-local onboarding binding. A workload borrowing that address cannot release it.

An IP conflict key is the physical allocation space, family and normalised address across every competing purpose, tenant and overlapping prefix in that space. A local socket conflict also includes effective space, translated path, transport, destination, port, classifier and overlapping ingress scope. Two different owners assigning different slot keys cannot escape the physical conflict. A changed purpose, family, site or provider mapping requires explicit migration if an older generation still exists. Always search prior logical bindings as well as the new exact key.

### Dispositions and guarantees

| Disposition | Read | Effect |
|---|---|---|
| `fixed` | Verify supplied value, scope, right of use and collision evidence | No allocator change |
| `borrow` | Resolve an exact external record and verify its owner and permitted use | Consumer edge only, no allocator release |
| `require-existing` | Verify the pre-existing owned binding | Missing state blocks, no creation |
| `ensure` | Reuse the valid binding or prove a genuinely new slot | Reserve if absent, commit, retain and eventually release |
| `replace` | Identify old and proposed generations | Separately approved overlap, cutover, drain and retirement |

Providers advertise exact reservation, allocate-next, owner-key lookup, operation inspection, conditional update, uniqueness domain, transaction unit, clock and lease model, renewal, durable exclusion, commit and release guarantees. A permanent create can provide a durable hold with no renewal. A provider with no native commit may record commitment in the binding store only when the external record already provides durable exclusive use. A lookup-only profile can never satisfy a required new allocation.

## Resolution algorithm

1. Read the slot, any previous generation, retained references and outstanding operation under a scoped consistent view. If an effect may have been sent, inspect it first. Never allocate around it.
2. With a binding, read the exact external record. Compare authority, record generation, slot marker, owner, space, family, value, assignment rights and epoch. Check current validity and renewal needs. A verified committed record satisfies the need regardless of free count. A valid hold can resume only by an authorised continuation.
3. Without a local binding, query the authoritative slot index. A record there implies recovery or adoption. A missing read capability requires an equivalent complete durable registry and an exclusive issuance path. Missing history after a store loss is an unknown state.
4. Only proved absence at both boundaries permits a new `ensure`. Pin availability and usable candidates for all required scopes. Filter exclusions, routes, conflicts, tenancy, quotas, policy, address family, headroom and failure domains. Distinguish incomplete search from exhaustion.
5. The planner makes tentative assignments in memory. Deduplicate shared slots and account once per physical resource. Try other candidates within the deterministic budget before any mutation. Return a proposed preparation stage or an exact plan with a required exact reservation.
6. Admit the precise permitted operation. In one conditional store transition check expected absence or generation, claim the logical slot, record immutable intent and stage the work. Use an allocator that enforces physical exclusion across every writer. A lock seen by only one client is insufficient.
7. At dispatch, recheck scope, evidence age, grant, current authority and allocator precondition. Record and consume the permit before submission. Verify the returned record against the proposal. Persist the receipt and held binding before allowing use. An unexpected address remains protected pending disposition.
8. Materialise the exact configuration, requalify and obtain any required approval. Verify the prepared device state. Confirm durable use rights before the first possible traffic exposure. Establish the committed allocation and consumer bindings. Release is separate work with a fresh proof.

**Commit timing depends on the device.** A genuinely inert listener can be staged under an adequate hold, then verified, committed and activated. If creating a listener could receive traffic immediately, commit durable rights before the create. DNS publication is not the first possible exposure on an already routed address. A renewable lease that may expire during an unattended outage is insufficient for a continuing listener unless a separately qualified owner guarantees exclusion for its lifetime. Prefer a durable reservation. The SDK cannot keep a lease alive after the caller stops.

### What can be approved

| Proposal | First approval | Subsequent preview |
|---|---|---|
| Exact address | Reserve only that address under the stated preconditions. Exact dependent actions can be included if fully known and gated. | A different value or footprint invalidates the dependent approval |
| Next available | One allocation in a particular pool with explicit family, owner, limits, allowed range, cost and expiry behaviour | After verifying the result, approve the concrete device, name, DNS and other dependent changes |
| No valid capacity | No allocation work | Explain the deficit, protected units and permitted alternatives |

A request for three addresses in a provider with one-at-a-time allocation needs three distinct recorded intents. Sort by stable conflict key and use conditional admission. If the third fails, keep dependent exposure closed. Inspect every attempted effect. Compensate only known unused holds or retain them under explicit policy. Multi-provider transactions cannot assume atomic commit.

### Lifecycle and restart

```text
Absent → PendingReserve → Held → PendingCommit → Committed
                             \                       |
                              +------→ Retained ←----+
                                           |
                                    PendingRelease → Released
Any dispatched effect without proof → InDoubt → inspect original operation
Any ownership or generation mismatch → Conflict → reviewed repair
```

`Retained` protects use during cancellation, drain or rollback. A committed allocation may remain active for other consumers. Check retention before every release. A permanent record can reach `Committed` with a verified local transition. Lease renewal is a separately admitted operation on the current epoch. Return `renewBefore` with the clock uncertainty and safety margin to the host. Expiry stops new dependants. Inspect both allocator and device before any reuse. Never treat a deadline as a successful release.

| Last durable evidence after failure | Next permitted move | Forbidden shortcut |
|---|---|---|
| Intent, permit proved unused | Resume the same approved operation if still valid | Invent another slot |
| Permit consumed, reply lost or store crashed | Inspect by original operation and source correlation, preserve exclusion | Retry a create on timeout |
| Provider applied, binding commit lost | Read operation and exact record, then conditionally rebuild the binding | Accept a record by matching IP alone |
| Provider reports no matching record | Require proof of no effect and no possible late completion, or hold | Interpret an eventually consistent miss as safe to resend |
| Another request took the last address | Record refusal, refresh capacity and review a new proposal | Substitute another address under the old approval |
| Held address outside the approved range | Keep it quarantined, investigate and plan conditional release | Render or publish it |
| Existing record changed or removed | Block exposure and return a conflict with both observations | Automatically allocate another IP |
| Device result uncertain | Inspect device and any peers, protect every dependency | Release a possibly live VIP |
| IPAM commit failed after inert staging | Keep staging unexposed, inspect and recover or remove verified unused work | Publish a DNS answer |
| Release acknowledgement lost | Inspect the old generation, distinguish absence from reuse | Delete a new occupant at the same address |

### Worked allocation transcript

For Shop East, `public` is the explicit sharing slot of both public listeners. Its scoped key is abbreviated `K`. Records below are synthetic.

Keep the stable need, reservation request, provider-side operation and later command IDs distinct. The reservation in this transcript is correlated by `op-701` for its lifetime. `op-702` commits the existing hold under the expected epoch. `op-703` releases the same record under the then-current epoch. Each has a separate command receipt. Where the provider only recognises the original operation, inspect that operation and the expected transition on its record. The [SDK mapping](integration.md#existing-identity-and-reservation-paths) describes the single journal and its slot index.

| Session | Call or transition | Result |
|---|---|---|
| A | `bindings.get(K)`, `capacity.lookup(K)` | Both prove absence. No older logical binding |
| A | `availability(public-east/v4)` | One usable address at observation 17 |
| A | Approve next in `203.0.113.40–49`, record `op-701` for K, send `capacity.ensure` once | Reply interrupted |
| A after restart | `inspect(op-701)` and read `ip/735#g1` | Slot K, `203.0.113.40`, owner Shop, epoch 1, durable hold |
| A | Persist held output and preview | One address, `:443` and `:80`, one HA authority |
| A | Commit `op-702` before a directly exposed write, verify both peers and serving path | Binding version 3, record 735 active, two consumers |
| B | Lookup K and exact record 735 | Same address, zero reserve calls. No need to search for a free IP |
| C | Retire the redirect | Remove its verified edge. HTTPS keeps record 735 |
| D | Withdraw service, verify drain, wait out rollback and clear references | Conditional release `op-703` of record 735 generation 1, verify and tombstone |

## Other capacity

Use separate typed units for address families, VLAN IDs, route domains, SNAT ports, listener limits, licensed modules, connection budgets, TLS throughput and shared chassis headroom. Name the accounting domain and replenishment rule. Inventory figures can be advisory. A hard reservation requires an authority that enforces it.

For a pool with capacity 100, current committed consumption 62 including Shop, other non-overlapping holds 8 and failure reserve 15, remaining headroom is 15. A green deployment needing 18 extra units is short by 3. It cannot count the 12 units of blue as free while blue is a rollback target. For an HA pair check that the required survivor can carry the failover demand. A floating IP consumes one address. Replicated configuration can still consume two sets of device-local resources.
