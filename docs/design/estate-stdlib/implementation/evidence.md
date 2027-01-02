# Estate SDK implementation evidence

[Work in dependency order](tasks.md) · [Conformance cases](conformance.md)

## T00 fixture integrity

The integration checkout includes design revision `a2814f982` and target
`c21dda5e2`. The latter supersedes the repository map's target
`532cc4a7b`. Qualification uses the pinned companion checkout tags
`bigip-shared-object-v13` and `bigip-connections-v1.3`.

The synthetic fixture SHA-256 is
`7ca9eaffb07fb3a5272afb39d10b5d6a9ffb74b3bd3e79a8108238f3c8583336`.
The loader checks the schema, all 12 shape rows, all 30 pair traces and all 14
join rows. The recorder compares exact ordered calls, including native writes
separately from logical submissions. T00 exercises I00 and I12 at the fixture
boundary.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-estate --test estate_contract refused_waf_still_counts_an_unexpected_pool_write` before trace verification | 1 failed. The unchecked recorder accepted a Shop pool write after HTTP and WAF submissions. |
| `cargo +1.101.0 test --locked --offline -p bigip-estate --test estate_contract` | 8 passed. The same write fails trace verification at index 2. A duplicate allocation and a missing standby read also fail trace verification. |
| `cargo +1.101.0 test --locked --offline -p bigip-estate --test providers` | 2 passed. |
| `cargo +1.101.0 clippy --locked --offline -p bigip-estate --test estate_contract -- -D warnings` | Passed. |

The expected attempt sequence in P05 stays HTTP, then WAF. The recorder detects an
extra native call even without a Shop submission. These tests are harness
qualification. A real decision loop, durable state, crash recovery, CARS
settlement and lab behavior require their own evidence. T01 is eligible.

## T01 portable inputs and exact pins

Target and companion pins are the T00 revisions. The prerequisite is the T00
fixture harness at `24d729764`. Tests cover I01 and I12 and the authoring
portion of A43. The first corpus assertion failed on `portable-roots`, where
the empty reader returned zero documents instead of four.

The reader parses every YAML stream listed in the examples. It attaches a file,
one-based document index and line and column to JSON pointer paths. It rejects
duplicate and ambiguous YAML before interpreting record roles. The canonical
digest preserves opaque string revisions and normalises declared assignment
sets. The catalogue rejects differing content under the same namespace and
exact revision. An assignment grant supplies the expected immutable content
and accountable owner for each usable definition. The Store and Help test
checks their independent assignments and shared estate. A second test resolves
three unchanged Shop definitions through four estate selections.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-estate --test estate_contract` | 18 passed, including 10 definition and catalogue cases. |
| `cargo +1.101.0 clippy --locked --offline -p bigip-estate --all-targets -- -D warnings` | Passed. |
| `python3 tools/check-layers.py` and `python3 tools/check-errors.py` | 110 edges and 398 error codes passed. |
| `python3 tools/check-links.py` | 3,907 links checked with zero broken before this evidence entry. |

The tests use only synthetic inputs and make zero provider or device calls.
A43's address and projection-edge assertions require later allocation and
shared release work. Registered payload schemas, expression interpretation and
mandate intersection belong to the subsequent compiler and registry passes.
T02 is eligible.

## T02 typed operations and composition

T01's exact reader and catalogue at `f3dbba6cc` are the prerequisites.
The fixture cases exercise I01, I02, I03, I10 and I12 for read selection and
pure composition. With the method check omitted, the read-expression test
failed because it obtained a question for the DNS writer's apply operation.
The same call returns a blocker with the check restored.

The pure registry validates request and response types, selected purpose and
scope, and the declared operation lifecycle. Composition checks required slots
and defaults, delegates each edit explicitly and retains both locations when an
edit conflicts. TLS fixtures compare equivalent effective settings for a
borrowed parent and standalone fragments, then verify that rotated material
requires an authorised child. Import lookup checks the exact content and
accountable owner as well as export form and consumer. Reachable value
dependency tests return the full cycle without touching unrelated values.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-estate --test estate_contract` | 24 passed, including 6 typed import, registry and composition cases. |

These tests make zero mutating calls and establish no installed-profile or
vendor qualification. Evidence validation, general purpose selection across
multiple sources, effect execution and cross-language handlers require later
passes. Certificate handles represent supplied public identity descriptors
until the pack and custody provider verify actual material. T03 is eligible.

## T03 scoped inventory and publication

T02's typed registry and composition at `b161efa09` are the prerequisites.
The embedded inventory tests exercise I02, I08 and I12 for A21, A22, A23, A24
and the access-epoch portion of A38. In the first negative-control run, a
copied cursor used by a second reader returned the next row. Restoring the
principal binding made the same request return a cursor error.

Tests compare public rows, projected fields, both ends of a returned edge and
the continuation for filtered and full grants. A partial empty result returns
unknown for a previously known row. A failed publication keeps the last
complete head. The older writer loses its fence while staging and a replay
of a successfully published manifest returns its original pin.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-estate --test estate_contract` | 30 passed, including 6 inventory cases. |
| `cargo +1.101.0 clippy --locked --offline -p bigip-estate --all-targets -- -D warnings` | Passed. |
| `cargo +1.101.0 metadata --locked --offline` for the Python and WebAssembly manifests | Both passed after regenerating only the parser dependency entries. |

The producer and reader grants in these tests are synthetic. Publication is an
embedded conditional operation. Distributed storage, subscriptions and device
inventory adapters need separate tests. There are zero attempts against a
device or external provider. T04 is eligible.

## T04 qualified vendor comparisons

T03 at `3cd71e22b` supplies the scoped observation boundary. This fixture
slice covers I02, I09 and I12 for A19, A20, A25 and A26. With the build check
removed, a B2 reference matched B1 observations on the consumed field. With
the check restored, the same comparison fails before resolving any field.

The comparator reuses the native object's observation, field state and
provenance types. Tests distinguish equivalent effective values from different
winning layers. A same-name customer object keeps its user classification
even when all consumed values match. A truncated or conflicting parent and an
unqualified pack default remain unknown, with exact affected fields visible.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-estate --test estate_contract` | 34 passed, including 4 vendor comparison cases. |
| `cargo +1.101.0 clippy --locked --offline -p bigip-estate --all-targets -- -D warnings` | Passed. |

The bundle, capture and qualified defaults are fixture inputs. No actual product
release, live adapter or broader vendor catalogue is certified. T05 is eligible.

## T05 common placement qualification

T03 at `3cd71e22b` is the scoped-inventory prerequisite. The fixture
exercises I02, I03, I05 and I09 for A16, A17 and A27. The negative control
accepted a refreshed path from the management address space when the exact
source-space check was omitted. The restored check rejects that path and
points at the estate's public-path declaration.

Stock placement output, supplied and worker proposals go through the same
population, writer, cohort, capability and path checks. Tests reject a public
network for a private listener, repeated failure domains, the wrong site,
missing WAF capability, missing coverage and an assignment pin mismatch.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-estate --test estate_contract` | 39 passed, including 5 placement fixture cases. |
| `cargo +1.101.0 clippy --locked --offline -p bigip-estate --all-targets -- -D warnings` | Passed. |

The result accounts for tentative capacity. These fixtures offer no placement
leases, dispatch permits or device mutations. Validating actual live paths and
writer generations needs the separate pack and lab gates. T06 is eligible.

## T06 sealed deployment graph

T02 at `b161efa09` and T05 at `ce5286766` supply typed values and
qualified placement. The synthetic graph checks I03, I04, I06 and I09 for
the graph portions of A46, A57 and A60. The first run with the shared-closure
check disabled admitted a graph despite unresolved shared prerequisites.
The restored check returns the explicit blocker.

The graph test asserts the exact shared, material, native-reference and
traffic-path edges for the four-unit fixture. Renaming roles and reversing
input declarations preserves the order and material digest. Missing packs,
incompatible output types, missing native producer facts, empty unresolved
joins and dependency cycles fail with their source paths.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_graph` | 5 passed. |
| `cargo +1.101.0 clippy --locked --offline -p bigip-orchestrator --all-targets -- -D warnings` | Passed. |

This graph uses a registered fixture pack. It makes no external calls. A
real compiler must supply resolved imports and joins, while runtime still
has to prove each prerequisite and reserve the reported conflict domains.
T07 is eligible.

## T07 scoped configuration comparison

T04 at `efe91df39` and T06 at `d336220fd` are the prerequisites.
The fixture covers I00, I06, I09 and I12 for C01–C04. With the cross-target
relation check omitted from the aggregate, the handoff test incorrectly
returned a complete match even though the ingress pool used another site's
socket. The restored check rejects that result independently of the local
facet verdicts.

The SDK preview freezes the configured peer set and mandatory pack facets
before reading results. The native pair fixture uses the example WAF
declaration. It records a match for the visible active member and unknown for
the missing peer. The graph fixtures also reject equal but incorrect peers,
and distinguish an explicitly authorised member-local difference from an
unexpected variation.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_graph -p bigip-control --test estate_pilot` | 9 graph and consistency tests and 1 SDK pilot test passed. |

The SDK test is a fixture-only preview. It sends zero device or service writes.
It does not certify the live Gate 1 run or a complete Shop projection. Exact
settlement, real pack qualification, captured inventory and lab runs remain
separate. T08 is eligible for the conditional history foundation.

## T08 conditional history

T07 at `a36f7beaa` supplies the read-only graph and consistency contract.
The history fixtures exercise I07, I08 and I11 for A41's conditional commits,
outbox state and dispatch boundaries. Without the uncertainty fence, a store
error let the existing session continue after a commit with an unknown
outcome. With the fence restored, that session has to reopen.

The crash test injects a failure before and after each of seven checkpoint
transitions. Reopening retains one attempt. A crash after permit consumption
and before any send leaves it outstanding. The test stops at that state
without fabricating a deployment result. The Unix process test reopens the
encrypted journal in another process and confirms a replay cannot create a
second attempt. A stale conditional write creates no outbox or attempt.

## T09 bounded decisions and late material

The reducer keeps accepted and uncertain work associated with its original
task and attempt. It can return one inspection, release, claim, qualification
or settlement proposal. A controller pause retains the same eligible set.
A newer head fences new work while permitting evidence for an older outstanding
effect. Replaying a verified event leaves the checkpoint version unchanged.
A contrary receipt quarantines the scope.

With the approved material check removed, a late result at another policy
revision incorrectly released the old candidate. The restored check requires
a successor candidate. These cases exercise I05–I08 and cover the pure
decision portions of A13 and A62–A65.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_driver` | 8 passed, including 14 before- and after-commit injections within one fixture. |
| `cargo +1.101.0 clippy --locked --offline -p bigip-orchestrator -p bigip-journal --all-targets -- -D warnings` | Passed. |

Faults and outcomes use synthetic effect receipts. One case uses a real Unix
journal and a fresh process. Neither run contacts an appliance. The public
direct loop, native effect qualification, complete crash matrix through actual
provider calls, and final conditional CARS settlement still require their
implementation and evidence. T10 is eligible for stable identity records.

## T10 stable identities and names

The conditional history at `85384930e` is the prerequisite. This fixture
slice covers I01, I05 and I08 for A07 and A08. With case-normalised native
collision checking omitted, the second binding claimed the same name.
The original assertion fails in that build and passes once the check is restored.

The tests cover opaque IDs with leading zeroes, durable parented children,
qualified alias reverse lookup, name reuse across accepted versions and
separate mirror repair results. Both a re-read after reopening and a newer
desired writer preserve the existing common name.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_driver` | 11 passed, including 3 identity cases. |
| `cargo +1.101.0 clippy --locked --offline -p bigip-orchestrator --all-targets -- -D warnings` | Passed. |

These cases record supplied, attributed identities. They never issue a number
or change an external mirror. Conditional acquisition and actual provider
substitution still require the subsequent stages. T11 is eligible.

## T11 and T12 reservation and shared-release history

The allocation adapter now checks the durable slot before contacting a capacity
provider. A reply lost after send retains the reviewed provider and operation
for inspection after reopening, even with no free capacity. Two slots competing
for the last physical address cause one provider send. The second send reappears
in the fixture if the physical occupancy check is removed. Compensation remains
ineligible where consumer coverage is partial or a consumer protects the address.

Shared preflight evaluates the entire required set, including installation mode
and reusable owner evidence. A failed WAF activation after a valid HTTP
installation leaves HTTP active and the consumer without either use edge.
Promotion validates every required member and persists exactly one publication.
Removing the exact membership comparison incorrectly promotes a release with a
missing peer. Restoring it keeps that release closed. Pending use protects the
projection against retirement.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_driver -p bigip-control --test estate_allocation` | 17 passed, including three allocation and three shared-release cases. |

Provider and owner outcomes in these fixtures are synthetic. Shop's production
native dispatch, current group delta, member inspection and shared-use fencing
must also qualify through the public loop and the lab traces.

## T13 native Shop rendering and ConfigSync delta guard

The control fixture reads the Shop 1 definition, supplies the selected pair
and stable native inputs, and compiles the resulting BIG-IP edits through the
SDK placement bridge. It checks the monitor, members, TLS profile, managed WAF
rule and virtual server, and checks that the imported HTTP profile and WAF
policy are borrowed. Changing only the bound address changes the admitted
material digest. The stage declares running, activation and save obligations
for the selected members. The T12 failure fixture retains HTTP without
releasing Shop when WAF activation fails.

The guarded ConfigSync fixture checks both the exact reviewed group delta and
peer membership/revisions. An unrelated policy field or partial group coverage
blocks submission. Removing the comparison sends the command in the unrelated
policy case. After a lost reply, reopening checks the original attempt on both
peers and there is no second send.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-control --test estate_pilot` | 2 passed. |
| `cargo +1.101.0 test --locked --offline -p bigip-execution --test config_sync` | 5 passed. |
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_graph` | 9 passed. |

The complete group delta in this fixture is supplied by the recording backend.
A live appliance delta reader and live activation and save evidence are still
required for the pair gate.

## T14 session and final settlement fixtures

The authorised session persists the selected driver mode. Direct and controlled
calls use the same release, claim, qualification, attempt and receipt. The
fixture drives the same owner operation both ways, loses the reply, reopens the
history, verifies the original attempt on inspection and compares the two
accepted reports. Each path sends once. Direct continuation refuses a controlled
run, and a principal that loses access cannot reopen or inspect the result.

The settlement transaction checks the latest desired head, the admitted CARS
contract, all successful work and complete scoped observations. One peer is
insufficient. A new accepted desired head blocks the older run even with a
current checkpoint and a matching observation cut for that older graph.

For shared prerequisites the approval binds the projection set. Every member
of that set needs a protected consumer use before work can be released. Removing
this check lets the fixture release the consumer with no protected edge. Once
restored, protecting only one of two releases still cannot release the consumer.
Expired owner evidence also prevents a later claim.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_driver --test estate_graph` | 26 passed, including the direct and controlled comparison, desired-head race and shared-closure guard. |
| `python3 tools/check-layers.py` and `python3 tools/check-errors.py` | Passed. |

The end-to-end session fixture covers one owner operation. The full Shop pair
trace, native executor, conditional publication adapter and live cut are still
needed for gate 2. Binding implementation is deferred until the Rust lab gate.

## T16 onboarding scopes and replacement fixtures

The fixture reads the documented onboarding and assignment definitions. The
pair has independent checks for both physical members and common group
requirements. An independent authority has only local checks. Verify returns
observed drift without a write proposal. Converge proposes one reviewed
managed attachment, while an external authority rejects that same request.
Removing the management boundary makes the external write assertion fail.

Bootstrap requires an out-of-band route and pinned identity. Replacing only
one member invalidates proofs from the previous authority generation. A
replacement proposal requires evidence of the old member's isolation and
applies only to the scoped new member and group.

## T17 twelve portable projections

The shape fixture uses the three workload definitions, four estate definitions
and their inventory populations. Its synthetic proposals bind each assignment
independently. The twelve projections agree with the documented listener, VIP,
site and physical-view counts. All 135 physical views retain exact member
identity and writer or receiver role. The checks include ports, private source
classes, same-site handoff addresses and zero application work for dormant and
external members. An assignment cannot consume a selection qualified for a
previous revision.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_graph onboarding` | 2 passed. |
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_graph topology` | 2 passed. |

These are portable projections. Native fields and provider operations for the
whole matrix, alternate floating and remote-private evidence, and live
qualification remain open. Read-only lab discovery reached BIG-IP 21.1.0.4
build 0.0.3 on the first guest. Its `control-ha` group currently has one
member. The second guest was stopped. This inventory check is not a lab gate.

## T18 and T19 ingress joins and external routing

All fourteen group vectors produced the specified ingress offers. They keep
whole-group deployment success separate from local same-port material. A
split group changes the deployment set. Missing West membership blocks both
sites in the common-group case even when historical successes exist. Removing
the scope check made G06 offer East. The tests reject wrong-site and wrong-port
values, duplicate sockets and changed attachment generations. A newly supplied
address requires a successor candidate.

The routing fixture uses both pairs at each of the two sites. It checks primary
and fallback priority, exact peer evidence, saved state and the native forward
and return tuple. A mismatched return, wrong T3 source, T2 automap, unavailable
alternatives or direct fallback prevents qualification. Removing the source
translation check lets the fixture accept T2 automap. The resulting dependency
is read-only and carries no native T3 object to mutate.

## T20 bounded endpoint provider reads

The endpoint registry fixture exercises all eleven source profiles with
independently authored page callbacks. Reordering and equivalent aliases leave
the same capacity. Denial, partial or filtered coverage, a repeated continuation,
a generation gap and conflicting duplicates cannot qualify removal. An EC2
address change retains the source identity, needs independent corroboration
and does not change the West set.

The Cloud Map reader checks the regional namespace and service ARNs on the
signed management route and brackets each bounded page with the membership
revision from the signed discovery route. It carries the native continuation
through the endpoint registry, retains the registration identity and reported
port, and leaves health unknown by default. An opt-in health observation
reads the exact selected instance IDs inside the membership bracket. A
status filter yields partial coverage and cannot prove removal or readiness.
Recorded wire tests cover pagination, foreign scope and replies, missing
health statuses, and a membership revision change. The caller provides the
authenticated AWS exchanges. The tests use fixtures.
[AWS Cloud Map ListInstances](https://docs.aws.amazon.com/cloud-map/latest/api/API_ListInstances.html)
[AWS Cloud Map GetInstancesHealthStatus](https://docs.aws.amazon.com/cloud-map/latest/api/API_GetInstancesHealthStatus.html)
[AWS Cloud Map DiscoverInstancesRevision](https://docs.aws.amazon.com/cloud-map/latest/api/API_DiscoverInstancesRevision.html)

The EC2 wire tests run `DescribeVpcs` around a bounded `DescribeInstances`
walk, validate VPC and returned owners, and carry the observed ENI and
attachment into the registry. The corroboration regression rejects a second
observation of the same socket with a different instance identity. Only
serving registrations contribute to the minimum capacity.
[AWS EC2 DescribeInstances](https://docs.aws.amazon.com/AWSEC2/latest/APIReference/API_DescribeInstances.html)

The target group wire tests pin the regional ARN, retain the registered
port and distinguish health from drain state. Equivalent duplicate rows
collapse to one registration. Conflicting rows, an unbound ARN or an
unsupported target type withhold the result. A zone filter produces partial
coverage. The instance path uses the separately scoped EC2 address route.
These AWS sources have fixture evidence. Live vendor qualification is open.
[AWS Elastic Load Balancing v2 DescribeTargetHealth](https://docs.aws.amazon.com/elasticloadbalancing/latest/APIReference/API_DescribeTargetHealth.html)

## T21 conditional DNS, orders and release tracking

The publication fixture compares the complete authoritative record version,
zone, view, binding and attribution. A TXT change affects only the named
challenge handle and verifies preservation of a concurrent order's value.
A lost certificate order commit reopens the original attempt and cannot create
another permit. The fixture checks custody and CSR correspondence, revocation
freshness and post-terminal cleanup. A tracked release proposes a successor
under the allowed fields, while the fixed release remains available.

The stock certificate parser verifies the signature of a DER PKCS#10 server
request and binds its full bytes, exact DNS names and public key to the
reviewed request. The fixture refuses a changed signature, a changed name
set, a foreign common name and a CA signing request. A full CRL signed by the
pinned direct issuer produces a bounded status proof for the exact issued
chain. The fixture exercises revocation, expiration, an unrelated signer
and an invalid removal entry in a full list.
[RFC 5280 certificate revocation lists](https://www.rfc-editor.org/rfc/rfc5280.html#section-5)

The stock OpenBao PKI reader checks the configured cluster around its
issuer-specific CRL read. An isolated TLS OpenBao 2.7.3 instance signed a
disposable CSR. The SDK independently verified the exact CSR and issued
chain. The journal admitted one precise signing attempt and the server
issued one certificate. A fresh process reopened the accepted attempt with
zero requests. The harness also dropped the response after a separate
successful signing send. The original attempt remained outstanding, and a
fresh process reopened it with zero requests. The SDK then matched the
original request and response in the protected audit cut, read the exact
certificate and pinned issuer chain, and verified the CSR and authorized
expiration. Recovery made four reads and zero signing requests. A fresh
process reopened the recovered receipt with zero requests. The server
independently showed one certificate per original send. The offsite capture
index includes `estate-openbao-pki-audit-recovery-proof.json`.

The reader proved good status and then verified revocation of the exact
accepted version in proof
`217cceff8f324edb036b1d72d40276fc9b9def4545dca743c7e0d75c90e9dbf8`.
The harness removed the process, keys and temporary files. This qualifies
the pinned role, single-cluster read and recovery from an authoritative
OpenBao audit pair.
[OpenBao PKI API](https://openbao.org/api-docs/secret/pki/)

The native ACME client pins an existing account, HTTPS directory and
certificate trust. It uses the same durable order history and admits one
submission per new order, DNS validation and finalization. Validation
requires a fresh authoritative read of the exact bound TXT value. In a
private OpenBao 2.7.3 run, an authoritative loopback DNS server returned the
observed value to the CA. The harness dropped both write replies. Fresh
processes reopened both permits with zero requests, inspected the original
order and recovered the one issued certificate. A later inspection retained
the same immutable proof. A substitute order was refused with zero requests.
A separate lost new-order response left its attempt outstanding and its
replay sent zero requests. Without the original CA location, the order
remains held. The provider inventory independently contained one new
certificate with the exact issued serial. The offsite index includes
`estate-openbao-acme-live-proof.json`. These tests use a private CA. The
Let's Encrypt staging and production presets share the pinned transport.
[ACME protocol](https://www.rfc-editor.org/rfc/rfc8555.html)
[OpenBao ACME setup](https://openbao.org/docs/secrets/pki/considerations/#automate-rotation-with-acme)

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_graph` | 19 passed. |
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_driver -p bigip-estate --test estate_endpoints` | 21 passed. |

Provider callbacks, authoritative DNS reads and certificate validation records
are fixture inputs here. The stock vendor reader and writer integrations and
live path, application, DNS and issuance qualification are still open.

## T22 through T26 host decisions, recovery, routing and engine scope

The host harness applies independent service checks to the SDK offers from all
fourteen group vectors. It repeats missing, stale, wrong-site and repaired
observations. The checks can narrow dispatch without changing the configured
SDK offer. No host test is recorded as a device deployment receipt.

The recovery fixture loses the original DNS inverse reply, inspects it before
continuing, waits for cached clients and requires a drained ingress before the
backend can change. Revoked rollback material and a failed DNS inverse retain
the entire protected reverse set and preserve the original failure separately.

The broker fixture replaces its worker after expiry and reopens the same
logical operation. It rejects target substitution, the old route and an
attempt to consume a routed permit without the current route. Redelivery
replays the same durable attempt. The reverse index processes one affected
node per page with 1,024 unrelated units in the graph and returns the same
scope at a larger page size.

The capacity harness races different native footprints against one service
floor and allows a distinct site to progress. A possible effect stays charged
after the worker's lease expires. The evacuation fixture checks all active
traffic groups, cumulative recipient capacity, no reacquisition and zero
remaining connections. The routed witness exercises verified fallback
capacity while an old path is impaired.

The engine fixtures detect overlap across an entire AS3 tenant and generated
objects. They reject changed lock keys and undeclared membership effects.
Mixed, missing and unsaved tenant results cannot produce success. The SDK
adapter connects the original AS3 task identity to separately verified tenant
readback.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_driver --test estate_graph` | 19 driver and 29 graph cases, including recovery, routing, impact, host policy, capacity and engine fixtures. |
| `cargo +1.101.0 test --locked --offline -p bigip-control --test estate_pilot --features document-types` | 2 passed. |

The cases show bounded behaviour under fixtures. They do not certify the full
multi-site live gate, real broker scalability or engine execution on an
appliance. Both BIG-IP guests now boot the same release and build. Each has a
single-member `control-ha` configuration, so the pair gate remains open.

The Rust lab reader queried `/Common/control-ha` on both guests through
host-key-verified SSH on 2027-01-01. It reported `revisionCompared: true`,
`expectedMembersPresent: false` and `converged: false`. Lab1 observed only
`/Common/lab1.lab` and lab2 observed only `/Common/lab2.lab`. The harness
permits read operations and emitted no mutation.

The two live guests contain different existing test workloads. Lab1 has
other qualification partitions and lab2 has application test partitions and
an Offsite listener. The historical `labq-lab27` snapshots record a pair.
Current live state was left in place.

## Bounded SDK native stage, local allocation and DNS encoding

A direct SDK session compiled an isolated pool through a native device
transaction. Deferring the candidate left the pool absent and recorded zero
commits. Accepting that same candidate committed one pool and reached the
settlement action. The fixture supplied peer readback. The Unix local range
reopened its original hold from an encrypted journal when the last address
had already been reserved. The RFC 2136 fixture checked complete value
prerequisites, exact TXT removal and rejection of aliased TXT values.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_driver --test estate_graph -p bigip-control --test estate_pilot --test estate_allocation --features bigip-control/document-types,bigip-control/ssh` | 56 passed across four test targets. |

A native stage currently requires an atomic or single-effect preview and
a supplied independent evidence reader. Multi-stage native workflows,
a live whole-group delta reader and live authenticated DNS transport are
still open.

The exclusive local range now records a release receipt in the same commit
that returns an unused address. The estate journal retains the physical
exclusion until the exact attempt and allocation receipt are independently
read. The restart fixture closes both callers after the allocator release
and before estate confirmation. A competing slot cannot reserve the address
until inspection settles the original attempt. It can then reuse the
address. A second call for the same release returns the recorded outcome.

## Direct comparison and selected source transport

Shop 1's monitor, TLS profile, pool and listener can be compiled as four
native stages. The fixture checks that the writable objects are disjoint,
that the union matches the full workload footprint and that the pool and
listener preserve their dependencies on the earlier objects. A listener
policy still depends on bounded native qualification for its apply cycle.

The direct run now reads the admitted CARS contract when a comparison
reader is configured. Two separately supplied peer views are used in the
fixture. The mismatched peer blocks settlement after one commit. Repairing
its observation and reopening the same request accepts a report without a
second commit or approval. A completed run returns the recorded report even
when its transition budget is exhausted. This fixture simulates peer state.

The native stage keeps its logical configuration authority in the graph and
binds the reviewed transaction to its selected management writer. The
fixture gives those distinct names. The ordinary device workload entry
point still requires a workload bound to that device. The reviewed estate
route checks the selected writer at preview and the original journal
authority before restart inspection.


The routed executor can bind native and provider workers to different units
of the same graph. Qualification requires complete route coverage and
checks the unit's effect, authority and fencing epochs before calling its
worker. Inspection can use the original exact route while another worker is
unavailable. The direct native fixture also checks that the independently
selected comparison worker can settle the same run without a second commit.


The blocking and async SDK expose the reviewed `ConfigSync` delta route.
The SDK fixture rejected an extra field before a send, lost a reply to the
exact reviewed push and inspected both peers with one send. Qualification
requires a complete delta from the selected writer connection. The stock
tmsh codec supplies membership and revision evidence. The whole-group delta
still needs native coverage evidence.

The literal reader requires a changed desired selector for removals and
records no reachability claim. The Kubernetes reader qualifies the Service
UID, named port, slice ownership, permitted manager and exact list resource
version. The HTTP fixture encodes continuations as data on the same origin,
rejects an unprotected exchange and stops on an expired native cursor.
`publishNotReadyAddresses` does not supply health by itself.

A loopback Kubernetes v1.35.0 API with disposable etcd qualified the stock
reader with namespace RBAC and verified TLS. Four reads consumed two
native pages. The result retained a ready member and a terminating member
on the reported port. Replacing the first Pod at the same socket changed
its incarnation and the observed generation while preserving the other
member. RBAC denial, a stale Service UID and a foreign owner reference each
withheld a result. The SDK sent only reads. The offsite index includes
`estate-kubernetes-endpoint-slices-live-proof.json`.
[Kubernetes v1.35.0 integration-test distribution](https://github.com/kubernetes-sigs/controller-tools/releases/tag/envtest-v1.35.0)

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-orchestrator --test estate_graph --test estate_driver -p bigip-estate --test estate_endpoints -p bigip-control --test estate_pilot --features bigip-control/document-types,bigip-control/ssh` | 58 passed. |
| `cargo +1.101.0 test --locked --offline -p bigip-control --lib --features document-types,ssh reviewed_group_push_uses_complete_delta_and_inspects_the_same_request` | 1 passed. |

A general whole-group delta reader and a single-call Shop 1 deployment
from an empty partition remain open. The later lab evidence covers selected
native deltas and publication from an already active listener.

The Consul v1 Health adapter qualifies the default namespace and partition.
It reads a pinned datacentre and service without a server-side health filter,
projects stable node and service identity plus registration epoch, and marks
ACL-filtered results partial even when empty. An older Consul index cannot
remove membership. Node address fallback requires an explicit selector. The
endpoint fixtures passed eight cases. Injected replies cover additional
wire failures. Live qualifications are scoped to the versions below.

An isolated Consul 1.21.4 server qualified the stock TLS reader against its
actual ACL response. An unfiltered consistent read retained two registrations
with distinct health. A node-limited token returned one member and native
filtered coverage, which withheld readiness. A replacement at the same socket
changed the registration incarnation and Consul index. The other member
retained its identity and health. A foreign datacentre was refused before
transport. The offsite index includes `estate-consul-endpoints-live-proof.json`.
[Consul Health API](https://developer.hashicorp.com/consul/api-docs/health)

The Docker Engine v1.45 reader inspects one pinned local bridge network and
selects addresses for one fixed service port. It preserves the full container
and endpoint IDs, treats bridge inspection as membership evidence, and keeps
health unknown. Fixtures reject a different engine or network before dispatch,
duplicate container IDs or addresses, partial coverage as removal evidence,
and missing membership in a wire response. The Docker endpoint evidence uses
injected API replies.

## Imported certificates and DNS publication recovery

The imported certificate provider verifies the chain against the supplied issuer
trust, the exact SAN set, validity at the supplied time and private-key
correspondence. Its fixture rejects a wrong name, key, root or observation
time. Revocation evidence is a separate input.

The DNS executor binds the approved grant, route, owner and record to the
journalled action. The fixture loses the update response and reopens the
original attempt from disk. An exact record read without attempt correlation
leaves the action pending. The correlated authoritative observation allows
settlement without resending. The fixture uses an injected DNS provider.

The OpenBao KV v2 resolver binds a worker-held text credential to its source,
mount, path, field and exact version. It reads through a protected HTTP route
only when the worker resolves the token. Fixtures reject a different
version, a version marked for deletion, a leased result and duplicate values
for the selected field. The KV response and its transport credential stay
outside the estate journal. This covers static text values with no deletion
time in the returned metadata. An isolated TLS OpenBao 2.7.3 instance
returned the pinned older version in one lookup after a newer version was
written. A separate worker credential inspected the exact dynamic lease
between two verified cluster reads. A version mismatch made zero native
requests. A simulated clock skew and a revoked lease both withheld proof.
The worker had metadata lookup and scoped static-read permissions. The
private process and its test values were removed. The offsite index includes
`estate-openbao-lease-live-proof.json`.
[OpenBao secret lease concepts](https://openbao.org/docs/concepts/lease/)

The native time reader checks the actual selected NTP association and
requires an approved, reachable upstream. It brackets the peer read with
system observations and combines root dispersion, half the root delay and
the measured offset into a conservative UTC interval. The validity check
requires the whole interval to fit inside the approved window. On lab2 and
lab3, the stock reader withheld time evidence with one native read per
peer. A successful `ntpstat` alone did not qualify either appliance. The
positive selected-peer and uncertainty cases use fixtures. The offsite
index includes `estate-native-ntp-readiness-proof.json`.
[NTP query program reference](https://www.ntp.org/documentation/4.2.8-series/ntpq/)

## Live onboarding of the estate lab pair

Lab2 and lab3 ran BIG-IP 21.1.0.4 build 0.0.3. After management identity and
the peer certificate fingerprint were checked independently, the SDK
committed the protected trust enrolment on lab3. Both appliances reported
the same two trusted devices with distinct self-device identities. The SDK
then committed the manual incremental `/Common/control-ha` sync-failover
group. Both member-local reads reported network failover enabled and auto
sync disabled. After lab3 reached matching LTM, ASM and APM provision levels,
the initial convergence required a one-time native full load from lab2.
The SDK independently read the same group membership and exact converged
revision from both appliances. This trace qualifies `add-peer` for the tested
route and build.

A separate run created one unattached scratch pool on lab2, checked the
pending cache transaction against the shared predecessor, then authorized the
whole-group manual ConfigSync through the SDK. It recorded one acknowledged
request and a satisfied result. Both protected management routes reported the
new commit on both devices. The live cache showed one native pool-create
message between those two revisions. The SDK's reviewed delta route still
needs a complete stock delta reader. Removal and the Shop service trace also
need their own evidence.

Both devices independently reported lab3 active after a native standby
handoff of `/Common/traffic-group-1`. The Rust `Standby` step moved that
traffic group back to lab2 under the same two-member check. Both devices
reported lab2 active and lab3 standby. The `standby` catalogue entry is
limited to the tested route and build. These checks cover member roles and
configuration convergence. Service traffic continuity requires its own live
trace.

A second live fixture paired nominal LTM, GTM, ASM and APM with minimum AFM.
It included an HTTP health monitor, weighted backend pool, TLS profile, a
disabled HTTPS virtual with an AFM rule-list policy, a published ASM policy
and an APM policy with a deny ending. The first sync encountered a conflict
after provisioning. The donor save and a newer commit made lab2 the source
recommended by both appliances. The next normal sync converged the DSC
revision and the four local traffic and security modules. The GTM wide IP,
pool, server and datacenter were then configured through each device's own
DNS scope. The independent reads agreed on the tested objects on both devices.
The paired captures record provisioning, ConfigSync and failover alongside
device exports. The fixture's listener remains disabled for offline analysis.
The Rust archive reader recovered all eight selected fixture objects and the
disabled listener state from each SCF, UCS and QKView. The QKViews opened with
an explicit 2 GiB decompression budget.

After the exports, the SDK observed the cache headers for one scratch pool
description change. Both peer views agreed on the predecessor and the pending
revision before and after the cache read. The live preview refused a changed
predecessor. A separate whole-group request reconciled the authorised scratch
revision and both devices reported convergence. The cache report contains
revision headers only. Full change attribution remains an independent
qualification requirement.

The stock reviewed-push route qualified one pool-description change in an
isolated sync-only group with ASM synchronization disabled. It compared two
cached native representations of the same pool from the same writer and
matched all effective fields other than the approved description. The
receiver reported the exact new description and both peers reported
convergence. Adding an unrelated pool to the pending group caused the stock
route to refuse the push. The receiver kept the prior description and never
received the extra pool. A separately authorised cleanup restored
convergence. A separate live run dropped the successful native reply and
blocked subsequent reads in the submitting process. Lab3 independently
reported the intended description. A fresh process resumed the original
journal request with a carrier that blocks all sends. The result was
satisfied, with convergence proved and acknowledgement still false. Two
additional live pushes qualified a change from round robin to member-level
least connections and a single pool transaction that restored round robin
while also changing the description. The stock reader proved the exact one
and two field deltas, and independent receiver reads verified both outcomes.
A separate live push changed an HTTP monitor timeout from 21 to 26 seconds.
The cache decoder required the seconds and milliseconds to denote the same
value and rejected any other effective field change. The receiver had already
persisted the approved value. The writer required its own native save of the
isolated partition. Independent saved reads then returned 26 seconds on both
members under the same converged revision. Another live test staged an HTTP
monitor timeout and a pool description in one transaction. The reader proved
the identical two object names in the pending and predecessor records. A
review omitting the monitor was refused and both receiver values stayed at
their predecessor. The complete review shipped both values, with independent
readback and convergence. The same guard also qualified a pool description on
the manually synchronized failover group while ASM synchronization was
explicitly disabled. Both appliances observed the exact pushed description.
Restoring ASM synchronization produced independent device revisions. A new
scratch revision on lab2 reconciled them. Both members confirmed the original
policy and scratch description, the same multi-module fixture, and a
converged revision. Other native changes and Shop's complete push footprint
need their own coverage evidence.

The NetBox 4.7 service reader resolves one explicitly selected physical-device
service through its address and interface records. It verifies native tenant,
site, VRF, parent and protocol/port scope. Reordered snapshots yield the same
result. A moving address, incomplete visibility, an unrelated parent and
missing explicit bindings prevent qualification. The transport fixture also
rejects a wrong or ambiguous API version and checks the exact GET paths.
Service registration does not supply readiness. Live NetBox, VM services,
fallback and IPAM coverage remain open. The response fields follow the
[NetBox service model](https://netbox.readthedocs.io/en/stable/models/ipam/service/)
and [REST API](https://netbox.readthedocs.io/en/stable/integrations/rest-api/).

The Rust DNS-over-HTTPS reader resolves scoped A and AAAA queries through an
authenticated resolver. The fixture checks the exact query and address family,
rejects an out-of-zone or recurring CNAME, and preserves the shortest remaining
TTL across the alias and address responses after subtracting their HTTP ages.
A negative answer with a scoped SOA has its own expiry. A resolver failure
supplies no endpoint observation. A separate verified HTTPS session with
Google Public DNS resolved both address families for `example.com.` and
returned usable lifetimes. The SRV fixture preserves published priority,
weight and port, resolves targets only in the authorised scope, and rejects
an incompatible fixed port before target lookups. Live SRV coverage remains
open. The transport follows
[RFC 8484](https://www.rfc-editor.org/rfc/rfc8484.html) and uses the wire codec
from [Hickory DNS 0.26.4](https://github.com/hickory-dns/hickory-dns/releases/tag/v0.26.4).

The RFC 2136 encoder can include a separately authorised receipt alongside a
conditional update of the business RRset. In an isolated BIND process on lab2,
the Rust-encoded update and receipt were sent over authenticated TCP with TSIG.
With the first response discarded, independent authoritative reads found both
the exact A record and its operation receipt. An incorrect predecessor receipt
caused the server to refuse the replacement and preserve both values. The
admitted replacement changed the record and receipt together. The test process,
TSIG key and temporary zone files were removed after qualification.

The stock Rust TCP provider was also exercised against an isolated BIND
primary on lab2. The first run exposed an overly strict readback check for
authoritative answers that also carry authority records. With that check
corrected, the Rust provider read back an exact A record and its receipt
after the update reply was discarded. A concurrent update elsewhere in the
zone advanced its SOA serial after the provider's final read and before
submission. The primary rejected the old SOA prerequisite and kept the
original address and TTL. The next reviewed update changed only the TTL.
A separate AAAA update was verified authoritatively. The four submitted
updates included one rejected prerequisite and three applied effects. The
read-only inspection path sent zero updates. The temporary server and its
files were removed. Stock TXT challenge custody and the complete application
deployment publication trace remain open.

The stock provider also rejects a positive answer synthesized from a
wildcard. Under the same bracketed SOA revision it checks the applicable
literal wildcard names before accepting a positive address or receipt.
Lab2 supplied a synthesized A answer for an absent owner. The provider
rejected it before submission. The lost reply, stale SOA, TTL change and
AAAA cases still passed through the authenticated route.


The floating handoff fixture keeps its two public port projections on the
same authority across a writer change, updates the receiver views, and
invalidates the selection material. The remote-private fixture uses one
fenced PostgreSQL writer at both sites. It requires the exact private path
and return from each consumer before projecting the writer. Wrong return,
expiry, a changed fencing epoch, and a read-only primary prevent a qualified
projection. Native application and live validation of these variants remain
open.

## Guarded native pool creation

The exact cache reader also admits one native creation of an empty pool with
standard defaults, an explicit description and a qualified balancing mode.
Every native field in that create is checked. The comparison accepts the
explicit baseline revision of the single incremental transaction after a full
push, even when the previous transaction body is absent.

The initial lab attempt saw a lower commit ID from the same originator and
refused before sending. The unused pending test pool was removed, the two
original proof objects were confirmed equal, and the isolated group was
reconciled before restaging. A different reviewed description then refused
with the receiver unchanged. The accepted pool converged on both members.
A save scoped to the proof partition on the writer left the revision
unchanged. Independent reads verified the pool in running and saved
configuration on both lab2 and lab3. The pool had no members, monitor or
listener attached.

The explicit inspection API was exercised on the same pair. It returned an
unknown result for an absent request while the approved change was still
pending on the writer. After submission with a discarded reply, a fresh
Rust process using a send-blocking carrier resolved the original recorded
request through peer reads. Both peers converged, and the original command
acknowledgement remained unknown.

The HTTP monitor creation path checks the whole native transaction of seven
messages. The root identifies the standard HTTP template, default probe
settings, explicit interval and timeout in seconds and milliseconds, and
six parameter records on the same monitor and transaction. The native
cache masks the password field. The reader also confirms credential absence
through the protected running configuration on the same revision. The lab
pair refused a different reviewed timeout and preserved the receiver's
predecessor. The approved monitor converged and had a 5-second interval,
a 19-second timeout and no credentials in both running and saved
configuration on each peer after the scoped writer save.

The group executor can now run an already staged, reviewed delta as a unit
of the durable Rust estate session. Qualification reads the independently
selected authority, the exact before-image on both peers, and the complete
pending writer delta. The live rehearsal discarded the push response. A
fresh process reopened the encrypted estate history, inspected the same
attempt through a send-blocking carrier, and settled a comparison of the
actual group revision separately read on each peer. The complete Shop 1
deployment with all native stages and publication remains unqualified.

An estate native review now binds the selected management writer and includes
the exact transaction fence as part of its write footprint. A native
partition with an absent AS3 declaration passed preview on lab2, where the
partition read returned HTTP 200 and AS3 returned HTTP 404. The fixtures
also changed AS3 ownership after preview and after admission. Each change
blocked the native operation with zero send attempts. A changed fence epoch
in a separately admitted fixture likewise produced zero writes.

On BIG-IP 21.1.0.4 build 0.0.3, the stock REST carrier committed one empty
pool and its one-record fence on the lab2 writer in one transaction. The
isolated `estate-stdlib-delta-proof` cache showed three messages for that
revision. The stock ConfigSync reader verified the pool, the internal string
data group, and the exact durable run and attempt record as two reviewed
roots. A different fence digest was refused and lab3 kept its prior revision.
The exact push converged. Running and saved configuration on both lab2 and
lab3 contained the expected pool and fence after the scoped writer save.
This qualification covers the empty round-robin pool with standard defaults
and its fence. The pair deployment that also configures members, TLS,
policy attachment, and publication still requires evidence.

The Rust history can now admit a successor candidate for late material at
the same desired head. The approval binds the preceding candidate and new
work. The tests preserved the original producer and its receipt across
restart, fenced the old consumer, and sent one newly approved effect. An
outstanding producer and a successor that removed a successful producer
were refused. This evidence uses deterministic fixtures.

A staged writer revision has a separate convergence obligation in the graph and
the history. The tests kept a staged revision in `NeedsSuccessor`, refused a
direct consumer and refused settlement even with complete apparent peer
readings. A successor that bound the staged revision and received fresh approval
could dispatch convergence without repeating the writer operation. These tests
certify the graph and history rules.

The stock Rust executor then staged an empty pool and its exact fence through
the pinned REST writer on lab2, under the qualified manual group and explicit
folder assignment read through `tmsh` on both peers. Lab3 retained the previous
revision while the writer effect reached `NeedsSuccessor`. A second process
reopened the writer review and the encrypted history, re-read the complete
pending delta, and admitted the separately approved convergence while
preserving the original writer receipt. The Rust session accepted eight CARS
obligations after an explicit scoped writer save and independent running,
unattached, and saved reads on both peers. The report matched the exact
accepted desired head. This rehearsal covers an unattached empty pool; the
scoped writer save was issued separately from the graph.

The same stock path created a default HTTP monitor and its fence in one writer
transaction. The first inspection could not match the cache message ordering
and left the estate attempt outstanding with lab3 on its predecessor. The
qualified decoder accounted for all nine messages, including each monitor
parameter and the fence receipt. A fresh read-only process verified the
original writer attempt without repeating it, and the separately approved
group effect converged. The final Rust report accepted eight obligations after
independent running and saved reads on both peers confirmed a 5-second interval,
a 19-second timeout, no credentials, and no pool attachment.

The restart fixtures also interrupt between the estate outbox commit and the
first native submission. With no native admission, inspection atomically seals
the original request as `NotSent`. An existing admission survives a racing
seal. When an admitted request has no attempts, inspection reopens the file
journal, takes the execution lock, and seals it while releasing only the
creation reservations belonging to that request. A later driver cannot send
the sealed request. The SDK and journal fixtures observed zero device mutations
during this recovery.

Exact native reviews use fresh AS3 ownership evidence during preview,
qualification, admission and the final pre-send check. A fixture primed the
ordinary absence cache, then installed AS3 and deployed a tenant before
the send. The native run recorded an ownership conflict with zero attempts.

The guarded reader also qualifies the credential-free HTTP GET and status
matcher emitted by the direct HTTPS lowering. The fingerprint includes the
exact native request, response matcher, interval and timeout. On the isolated
pair the decoder read all seven messages of a custom monitor creation. A
review that changed only the expected status from 200 to 201 was refused
while lab3 retained the predecessor. The exact reviewed revision converged
on both peers. This rehearsal used an unattached monitor and the protected
manual incremental carrier on BIG-IP 21.1.0.4 build 0.0.3.

A separate stock Rust session qualified the built-in HTTP parent on both
peers and committed the 5-second, 16-second monitor and exact fence once on
lab2. A fresh process read the original receipt before the separately approved
group push. The writer received an explicit scoped save. Independent reads
of running and saved configuration on both devices matched the exact request,
status matcher, timings, credential absence, attachment state and fence. The
session accepted eight CARS obligations in report
`374487a94f7778f7dbc5756424acad250c183f805185da39b54a889860e894ac`.

The native ownership check also qualified a read-only preview on the same
pair from a minimal Rust build without the optional declaration document
types. The protected REST reader matched the lab AS3 service's absence reply
for the exact proof partition. The fixture refused a generic 404, a reply
for another tenant and a declaration with an empty lock key.

A pool with one static IPv4 member produced three cache messages on the same
pair. They described the pool, the generated node and the member. The exact
delta recorded both changed roots and included the member, service port and
monitor in the pool digest. Omitting the node refused the push and left lab3
on the preceding revision. The reviewed push converged and a fresh process
reopened the original receipt through the inspection route. Independent
reads confirmed the member at TCP port 8080, the monitor reference and the
generated node on both devices. A scoped writer save left matching saved pool
and node entries on both peers. This qualifies the guarded group push after an
independently staged pool creation. The BIG-IP API also documents the
[member address used when a named node is absent](https://clouddocs.f5.com/api/icontrol-rest/APIRef_tm_ltm_pool_members.html).

A subsequent rehearsal qualified static IPv4 node creation on the same pair.
The guarded reader refused a standalone node review with a different address
and converged the exact one-message creation. The stock Rust session then
created a separate named node and its journal fence in one writer transaction.
A fresh process recovered its exact receipt and a separately approved push
converged. Independent running and saved reads after the scoped writer save
confirmed the address, fence and absence of pool attachments on both members.
The session accepted eight obligations in report
`fb06915e95ff0796c245655deff24e46b7366fdb17c5236b8eab710b95346357`.

A guarded pool creation through two existing named nodes used three native
messages without a node creation. An attempt to reference a missing named
node without supplying an address was refused before either peer's revision
changed. A review missing one of the two members also withheld convergence.
The exact pool delta converged with the original node addresses and monitor.

For the stock Rust stage, preview read and pinned those addresses on both
peers. The native writer committed the pool and fence once. The cache's
monitor diagnostic initially withheld the group push. The decoder now checks
the known monitor evaluation states without treating their operational
diagnostic as configuration. The restarted executor recovered the original
five-message revision and a separate approval permitted the push. After a scoped writer
save, independent running and saved reads confirmed both exact members, the
monitor, the fence and the absence of listener attachments. The session
accepted eight obligations in report
`f55af1a88e96a062df4562db9fe6c0af521851db2b8e11fa3b74257ce08a6c2f`.

Shop 1 now lowers its two static origins into distinct owned node stages.
Its pool references those native names without supplying an address that
could create an implicit node. Combined and staged compilation produce the
same write footprint and derive the dependencies on both nodes and the
monitor. The fixture compares the complete Shop projection, while the live
rehearsal above qualifies the node and pool effects separately.

The guarded group reader also qualified a manually staged client SSL profile
on the same pair. It verified the complete profile and certificate-chain
messages, the explicit cipher group and option mask, and the absence of a
chain passphrase. The conditional native create verb requires a separate
absence observation on each receiver, bracketed by reads of its exact
predecessor revision. A review with a different cipher group withheld the
push while lab3 retained that predecessor. The exact reviewed revision
converged and a fresh process recovered its group receipt. Independent reads
on both peers confirmed the options, cipher group, certificate and key
references. The protected evidence contains names and digests only.

The direct Shop compiler now declares the owned LTM routing policy before
its WAF bridge rule. This makes the policy part of the reviewed footprint
when starting from an empty partition. The listener preparation specifies
a disabled virtual server. The compiler fixture covers the policy ownership,
rule ordering and disabled listener for the combined Shop projection and
its staged lowering. Publishing and activating the listener on a pair
remain separate qualification steps.

The stock Rust TLS stage qualified the built-in parent, cipher group and
borrowed certificate and key on the same pair. A timed-out qualification
was reconciled with zero device attempts before its execution exclusion
was released. The plain and braced REST option strings were both refused,
and both appliances retained the original revision. The reviewed REST
array then committed the profile and fence together. The protected reader
accounted for all four messages, including the two identity references
repeated on the parent. Changing either of those references independently
withheld the delta. [F5 DevCentral discussion of the REST array representation](https://community.f5.com/t/edit-ssl-profile-fails-with-apierror-26214401/46446/3)

A fresh read-only process recovered the original stock TLS receipt
`f8e411afc8f574749ced00dc24927adcebbfcaf5e53d639acff8c0f49d524e69`.
A separately approved push converged on both devices. An explicit writer
save scoped to the proof partition was issued separately from the graph.
Independent running and saved reads verified the profile, fence,
certificate and key references, absence of a chain passphrase, and
absence of attachments on each peer. The session accepted eight
obligations in report
`943aadf9161901cfb786746e61e854e470741b9518c1cedf786e10416fe4e91a`.

Creating and publishing the WAF routing policy in one native transaction
was refused without changing either revision. Creating the unattached
draft separately generated four sync-visible messages, including creation
of the inherited `Drafts` folder. The protected reader accounted for the
folder, first-match policy, catch-all rule and exact ASM action. Changing
the action event or the folder inheritance refused the protected copy.
Leaving the folder out of the approval kept lab3 at its predecessor. The
complete reviewed delta converged, and independent reads on both peers
verified the draft, its WAF reference and the inherited group assignment.
This rehearsal used an independently staged draft on the guarded group.

Publication of the converged WAF draft generated six native messages.
The protected reader matched the three conditional removals to the
retained predecessor, including the draft's object identities. It verified
that the three published records described the same rule and WAF action.
Changing the action or a removed object's identity withheld the delta.
A review missing the draft removal also kept lab3 at its predecessor.
The exact reviewed publication converged. Independent running and
saved reads on each peer confirmed the published policy, exact WAF
reference, absence of the old draft, and no listener attachment. The
writer save was scoped to the isolated proof partition and issued
separately from the guarded group operation.

The staged Shop projection now gives the WAF routing policy its own
native unit. That unit requires the imported ASM policy. The disabled
listener consumes the separately prepared routing policy, pool, and
client SSL profile, and requires the HTTP and web security profiles.
The compiler fixture verifies these references and the combined
write footprint from the same Shop definition.

A disabled listener in the Sync-Only partition created a local-only
virtual address on lab2, while both peers retained the same group
revision. The failover rehearsal used the floating traffic group in
the existing Sync-Failover partition. Its disabled listener produced
eight messages, including creation of the virtual address and the
automatically attached ASM profile. The reviewed effect binds both
native roots and all five profile references. Enabling the listener or
changing route advertisement in a protected copy withheld the delta.

The failover group restarted its native revision counter after the
group policy change. The qualified cache retained the exact older
revision as the predecessor of the later timestamp. The exact reviewed
path verified that link independently before sending. A review missing
the floating address kept lab3 at its predecessor. The complete delta
converged, and fresh readback recovered the original group attempt.
Independent running and saved reads verified that both listeners were
disabled, with the expected references and floating address. ARP was
enabled and route advertisement was disabled. The scoped writer save
was issued separately. The rehearsal used a manually staged listener.
[F5 documentation on virtual addresses and traffic groups](https://techdocs.f5.com/en-us/bigip-16-1-0/big-ip-service-provider-diameter-administration/managing-failover.html)

A separate activation of the disabled listener generated one conditional
virtual-server message. The protected reader matched the retained disabled
creation, required the same native object identity and references, and
verified that the only configuration change was enablement. Substituting
another pool or port withheld the delta. A review with the wrong activation
digest kept lab3 at its exact predecessor. Both peers converged after the
exact reviewed push and independently reported the expected listener enabled
in running and saved configuration. The writer save was issued separately.

Both devices independently reported the original ASM sync policy restored
and the listener still enabled. Re-enabling ASM sync gave each device a
new group revision with a different originator. Both revisions had the
verified activation as their predecessor and contained the same configuration
effect on the generated ASM synchronization folder. The lab's reported
source sent one reconciliation, after which both peers independently
observed the same revision, the restored ASM setting, and the enabled listener.

The stock Rust listener stage qualified the published catch-all route, its
active ASM policy, the inherited failover and floating traffic groups, and the
absence of its new virtual address on both appliances. The graph initially
refused the test because its borrowed references lacked scoped facts. That
run made no device attempt. The completed graph included independently read
facts for those references.

The REST writer committed the disabled listener and its transaction fence
once. The protected reader matched all ten messages, including the generated
floating address, the injected ASM profile and both fence messages. In-memory
changes to enablement, route advertisement, a profile and the fence each
withheld the delta. A fresh process recovered receipt
`63465aa67420d86e655e7446c73655a0a1341f33ca19e7de85b3236ee9515b2a`
while the receiver still reported its exact predecessor.

A separately approved push converged. The writer save was scoped to the lab
partition and issued separately from the graph. Independent running and
saved reads verified a disabled listener, its expected references and the
exact fence on both appliances. The first comparison used assertions from the
node fixture and was refused. A fresh read-only comparison with listener
assertions accepted eight obligations in report
`f4de3de27c56d910ca341f1f3420dfc0b7580fe635b6c081ecccefe8d7991e09`.

On the isolated Sync-Only group, the stock Rust WAF draft stage proved both
policy names absent, the active ASM policy present, and the existing inherited
`Drafts` folder on both peers. Its preview emitted one native draft create
without a publish step. Lab2 committed once with the transaction fence. The
protected reader verified five native messages and withheld copies with a
changed action event or fence record. A fresh process recovered receipt
`675aad12fc3d8019f279d725fe7951928f3eaad2a76a1f4c00a5008805b89fc6`
while lab3 retained the predecessor.

The separate group push converged. Independent running and saved reads on
both devices confirmed the exact draft, WAF reference and fence, with the
published policy absent and no listener attachment. The scoped writer save
was issued separately. The comparison accepted eight obligations in report
`35dd7ebaaf8877c0b45386f870f78c7eef7467fdbd0124959c820e6d8c9433bf`.
The stock write used an existing `Drafts` folder. Native creation of the
folder was qualified separately by the manual rehearsal above.

The stock WAF publication used the original committed draft and its live
fence. The first review exposed a final-read error. Its REST transaction
queued zero steps and the journal recorded that no commit was sent. The
pair retained its exact draft revision. The corrected final read compares
the published name's absence and the separate draft before-image. A fresh
review admitted a distinct request, and the lab2 writer committed one
fenced publish command.

The protected cache retained the five draft messages and reported eight
publication messages. It accounted for three conditional draft removals,
three published records, and two fence records. Changing the ASM action,
a removed object identity, or the fence withheld the delta. A read-only
process recovered receipt
`884eeef467e2eebce4eace8d1d875518a85a4f63b858d9245550cabee0966ab9`
while lab3 retained the draft. The separately approved group push
converged on the exact publication revision.

Independent running and saved reads confirmed the published policy, exact
ASM reference, and original publication fence on both peers. The draft
was absent and the policy had no listener attachment. The lab2 save was
scoped to the proof partition and issued separately from the graph. The
comparison accepted eight obligations in report
`40ba65ed4b3c4d89d8b3c5b74373f087564366fc46fe977ad5c1858bbae85097`.
The protected artifact bundle records the refused first attempt, cache
shape, scoped delta, recovery, convergence and comparison.

A second stock HTTPS listener was prepared at `192.0.2.67` for the
activation check. Lab2 committed the disabled listener once, and the
protected reader accounted for all ten creation messages. The original
preparation receipt was recovered while lab3 still had its predecessor.
A separate reviewed push converged on the disabled revision.

The stock activation preview used that original writer receipt and the
exact converged disabled revision on both peers. Its only native edit
was a fenced REST PATCH setting `enabled` to `true`. Lab2 committed
once. The protected reader matched the ten retained creation messages
and the three pending activation messages. A changed pool reference,
port, or fence withheld the corresponding protected copy. A fresh
process recovered receipt
`88835d10dc709e0821b873b8c014e60fa6725dd216b62d4c8e2a17089e242f34`
while lab3 retained the disabled listener.

The separately reviewed group push converged. The writer saved the lab
partition separately from the graph. Independent reads of running and
saved configuration verified the enabled listener, both native fences,
all references and the floating address on each peer. The comparison
accepted eight obligations in report
`eb2a0b3ebed60d825bb7433076d4d17c913df984559bd0a4654f5e3d1cd2bbdb`.
Both peers subsequently reported the original ASM sync policy restored,
the listener still enabled, and the same revision after one reconciliation
of the equivalent generated folder effects.

The graph can admit a reviewed partition save after verified convergence.
Its reader must account for the entire persistence scope on each peer.
The lab's module-level `list` omitted virtual addresses, which require an
explicit component read. An authorized temporary SCF export on both peers
included those addresses and left the selected saved files and HA revision
unchanged. The export wrote an SCF and asset archive under `/var/tmp`.
The attempts with `/dev/shm` and a private in-memory mount failed on both
peers. A one-file `config-diff` included running state in its comparison.
File-event observation confirmed that this command created and deleted a
temporary SCF on each member. The live rehearsals used an explicit partition save with
independent scoped readback. The graph preview still requires a provider
that can read the entire persistence scope without a device mutation.
The graph save tests use independently authored whole-scope fixtures.

A separate comparison on the same pair accounted for all 42 partition
identities in each native export. It needed explicit reads for virtual
addresses, the partition root and APM client packaging. The independent
saved read needed both `bigip.conf` and `bigip_base.conf` from the named
partition. Its parsed field maps matched all 42 exported objects. The
read-only running views matched one exported field map directly and left
41 requiring a qualified normalization of defaults, references or file
metadata. The export preserved the saved files and HA revision. The stock
preview remains gated on a proven running projection. The offsite index
includes `estate-scope-readback-comparison-proof.json`.
[F5 BIG-IP 21.1 list command reference](https://docs.f5.com/cli/tmsh-reference/21.1.0/commands/list/)
[F5 BIG-IP sys config reference](https://docs.f5.com/cli/tmsh-reference/17.0.0/modules/sys/sys_config/)

A separate read-only save preview on lab2 refused an existing tenant held
by AS3 3.56.0 with `bigip.ownership.other`. It opened neither partition
snapshot and sent zero mutations. Independent reads verified the same AS3
declaration and HA revision after the test.

One direct invocation verified the existing enabled listener at
`192.0.2.67` on both appliances after ASM policy restoration. Its exact
address output qualified a successor on a temporary loopback-only BIND
authority on lab2. The signed grant covered one `A` record and its
receipt namespace. The SDK admitted a separate approval, conditionally
published `shop.estate-update.test.` with TTL 120, and accepted seven
independent comparison obligations in report
`687b53a4f097904b99baa0b02a25867a69ecd009e3cf4dd16ed17d3cbd3fdcad`.

The relay counted one signed update. A fresh process reopened the same
history and returned the same report with zero DNS exchanges, peer
readbacks or approvals. The lab harness removed the temporary authority.
This trace started from the independently qualified and saved listener.
The earlier rehearsals record the separate native preparation, sync and
save operations.
