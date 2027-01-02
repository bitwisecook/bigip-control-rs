# Estate SDK qualification

Each row applies to its listed operation and release. A fixture result covers the tested contract and failure cases. Lab qualification covers the specific routes and grants used by that test. The complete Shop 1, routed-estate, concurrency, and installed binding gates remain separate. [Implementation evidence](evidence.md) and [conformance cases](conformance.md).

## Native appliance operations

| Capability | Verified version or harness | Scope of the evidence |
|---|---|---|
| Peer identity, trust, ConfigSync and failover | BIG-IP VE 21.1.0.4 build 0.0.3 FIPS on lab2 and lab3 | Independently pinned management routes, explicit trust, manual sync-failover membership and controlled traffic-group transfer. Both peers supplied independent running and saved reads. |
| Native LTM and WAF stages | BIG-IP VE 21.1.0.4 build 0.0.3 FIPS on lab2 and lab3 | Selected monitor, node, pool, client TLS profile, WAF bridge draft and publication, disabled listener and later enable. Tests qualified exact ConfigSync deltas and fresh-process recovery for those effects. A general whole-group delta reader remains open. |
| Partition save | BIG-IP VE 21.1.0.4 build 0.0.3 FIPS on lab2 and lab3, plus whole-scope fixtures | Explicit lab saves and independent saved-state verification passed. The protected comparison accounted for 42 object identities and both partition files on each peer. The running field projection still needs qualification for stock read-only save preview. |
| Conditional external A publication | BIG-IP VE 21.1.0.4 build 0.0.3 FIPS and isolated BIND | A previously staged, saved and active native listener supplied the reviewed address. The direct path made one conditional update. A fresh process reopened the receipt with zero transport calls. |
| Native and AS3 overlap | BIG-IP VE 21.1.0.4 build 0.0.3 FIPS with AS3 3.56.0, plus engine fixtures | The live scoped-save preview refused an existing AS3 tenant before either snapshot or save. Fixtures cover generated objects, lock loss, mixed results and recovery. Each additional engine requires its own live qualification. |

## Stock providers

| Provider | Verified version or harness | Scope of the evidence |
|---|---|---|
| Kubernetes EndpointSlices | Kubernetes v1.35.0 integration-test distribution | Real core/v1 and discovery/v1 reads with TLS, namespace RBAC, native continuation, Pod replacement, stale Service UID and foreign ownership. Expired continuation uses a wire fixture. |
| Consul Health | Consul 1.21.4 | Default partition and namespace, consistent read, health projection, native ACL filtering, registration replacement and foreign datacentre refusal. An ACL-filtered view cannot qualify activation or removal. |
| DNS discovery | DNS-over-HTTPS fixtures | A, AAAA and SRV, exact names and scope, alias bounds, TTL, and negative answers. Required address-family coverage is enforced at the endpoint registry boundary. |
| EC2, ELB target groups, Cloud Map | AWS API wire fixtures | Exact AWS scope, registration ports, ENI and incarnation, bounded reads, health and drain distinctions, and qualified address corroboration. Live AWS account runs remain open. |
| NetBox, Docker and supplied directories | Wire and registry fixtures | Scoped versioned reads and identity or network checks. Filtered, expired or incomplete evidence cannot prove removal. Production releases and external allocation effects require operation-specific qualification. |
| Static credential and dynamic lease | OpenBao 2.7.3 | Exact KV v2 version, one protected dynamic lease, bounded clock agreement, wrong-version refusal before I/O, and proof withheld after revocation. Lookup supplies scoped lease metadata for the worker. |
| Pinned issuer signing and status | OpenBao 2.7.3 | One journaled CSR submission, read-only recovery of the original issued serial from a protected audit pair, and exact issued-version CRL good and revoked observations. |
| ACME DNS-01 | Private OpenBao 2.7.3 ACME service | Authoritative TXT readback, original order identity, one validation and one finalization submission, recovery of both lost replies, and stable inspection of the same issued result. A lost new-order response without the original location holds the attempt. The Let's Encrypt presets still need live qualification. |
| Clock observations | BIG-IP VE 21.1.0.4 build 0.0.3 FIPS and parser fixtures | Both lab peers withheld readiness without a proven approved upstream. Fixtures exercise selected reachability and a conservative UTC interval. Positive appliance synchronization needs separate evidence. |

## Reproducing provider observations

The protected `provider-harnesses` directory beside the offsite capture index
contains the Rust and Python sources for the isolated OpenBao, Kubernetes and
Consul runs, along with a source checksum index. Follow its README with the
matching Rust revision and vendor test binaries. Each harness generates
its own temporary configuration and credentials.

## Remaining gates

- Run one direct Shop 1 deployment on the lab pair from an empty qualified scope. Include all native stages, exact group convergence, independently proven save scope, listener activation, external A publication and final CARS settlement in that run. Reopen after each externally visible effect and compare with manually advanced execution. [Local deployment exit](tasks.md#pilot-2-a-complete-local-deployment)
- Qualify the routed workloads and the multi-site host gates with the intended device placements. Exercise T3 failure, active/active evacuation and the remaining live provider or engine claims only for their exact supported versions. [Routed and concurrency exits](tasks.md#pilot-3-all-workloads-and-four-estates)
- Complete the installed-language provider and recovery matrix after the Rust implementation and lab qualification. Each native and browser target needs its own packaging, capability and cross-process evidence. [Per-language delivery](../bindings.md#per-language-delivery)
