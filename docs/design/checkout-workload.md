# Place and deploy checkout across an estate

Use this walkthrough to trace an application name to the objects and devices
that a checked change can affect. Start with the one-site checkout fixture.
The walkthrough follows its LTM preparation and DNS publication, then shows
how a two-site release differs.

[Application schema](application-schema.md) · [Estate definition](estate-definition.md)
· [Python estate guide](../../bindings/python/docs/estate-deployment.md)
· [Execution contracts](execution-contracts.md)

## Application input

The [native checkout workload](diagrams/checkout-workload.yaml) defines three
LTM components. It describes their fields and links, independent of the
management host that will write them.

| Input | Value or rule in this example |
| --- | --- |
| Schema version | `1`. The compiler validates this before it resolves roles. |
| Application | `checkout`. Placement must name the same application. |
| Owner | `payments`. The journal uses this owner when it records a claim or a checked change. |
| Components | `health`, `backend`, and `listener`. Each gives its kind, edge role, full native name and fields. |
| References | `backend` uses `health` as its monitor. `listener` uses `backend` as its default pool. |
| Management | The components omit `management` and use the managed default. A borrowed dependency needs read evidence and receives no workload write. |
| Repetition | The fixture selects one edge unit. Dimensions and `for_each` are optional here. Use them if the same component repeats across selected units. |

The pool declares a member on port 8443. The listener accepts TCP traffic at
`192.0.2.10:443`. The monitor interval is 5 seconds and its timeout is 16
seconds. There is no TLS profile, certificate or public address allocation
in this input.

Use the native compiler for a document of typed resources and known
references. It resolves the workload against [placement](../glossary.rst#term-Placement).
For a connected Python device with access and a durable journal already
configured, this excerpt creates a draft:

<!-- example-links: checkout-native-draft -->

```python
from pathlib import Path

document = Path("docs/design/diagrams/checkout-workload.yaml").read_text()
tx = device.workload(document, placement={"edge": "east"}, request_id="checkout-r1")
```

[Device.workload](../../python-api/api/bigip_control.Device.html#bigip_control.Device.workload)
· [Native naming and ownership](naming.md#identity)

The draft sends no request. The complete [Python rehearsal](#rehearse-and-interpret-results)
uses the explicit estate graph instead. It exercises deployment order
and rollback without opening a device.

## Estate placement

The [rehearsal manifest](../../fixtures/estate/checkout-rehearsal.json)
declares revision `r1`. Its authority map selects these participants:

| Role in this example | Authority | Writer and only member | What it holds |
| --- | --- | --- | --- |
| Edge | `east` | `east-a` | LTM monitor, pool and listener |
| DNS | `dns` | `dns-a` | DNS server virtual entry, A pool and Wide IP |

<a id="checkout-topology"></a>

<!-- diagram: linked estate-topology -->

![The Wide IP publishes the east LTM listener, which sends traffic to the backend pool.](../guides/estate-topology.svg)

The diagram shows an HA pair for the edge. The fixture has one member, as in the table.

The compiler binds the edge role to the selected unit and resolves that unit
to authority `east`. Its native resources keep their full names. The
[authority](../glossary.rst#term-Authority) identifies the scope that owns the
configuration. The writer is the endpoint that receives a checked change.
The name starts with partition `Common` and has no folder below the partition
in this fixture. A key combines the authority, kind and full native name.
This is why `east:ltm/virtual:/Common/checkout` and
`west:ltm/virtual:/Common/checkout` can exist in the same release.

### Add an HA pair

The rehearsal has no HA peers and sends no ConfigSync. To use a sync-failover
group, define its members, designate one writer, and supply its floating
traffic group. Give the stage the reviewed prior group revision and the
authority map for every peer. Only the writer gets a device draft.
All peers must independently report convergence to the required writer
revision. Check the serving member and readiness again before the DNS switch.
The group can serve mixed revisions while it converges.

[Sync-group contract](layers.md#sync-groups) · [Define roles and groups](estate-definition.md#small-and-large-estates)

## Object mapping

The map below follows the checked fixture. The three top-level east keys
and their dependency edges also match the compiled native YAML. The
rehearsal's DNS graph is explicit. It supplies a DNS entry identity and the
listener it represents. It does not supply the native parent server name
or a complete device configuration. A connected native workload must resolve
that server and member through a reviewed [GTM bridge](application-schema.md#bridges-in-a-concrete-workload).

| Order | Target | Kind | Full key name | Evidence in the fixture |
| --- | --- | --- | --- | --- |
| 1 | `east-a` | `ltm/monitor/tcp` | `/Common/checkout-tcp` | Interval 5 and timeout 16 |
| 2 | `east-a` | `ltm/pool` | `/Common/checkout-backend` | Member `192.0.2.20:8443`. Requires the TCP monitor. |
| 3 | `east-a` | `ltm/virtual` | `/Common/checkout` | Destination `192.0.2.10:443`. Requires the backend pool. |
| 4 | `dns-a` | `gtm/server/virtual-servers` | `/Common/checkout-east` | Entry identity in this graph. Requires the east listener. |
| 5 | `dns-a` | `gtm/pool/a` | `/Common/checkout-a` | A pool that requires the DNS server virtual entry. |
| 6 | `dns-a` | `gtm/wideip/a` | `/Common/checkout.example.net` | Publication requires the A pool. |

The first link graph in this table is the native workload's resource graph.
The second is an estate dependency across authorities. It orders the LTM and
DNS participants. Do not copy the logical DNS entry name into a parent server
field.

## Preview and prepare

Use the [timeline](diagrams/checkout-timeline.html#definition) to follow the
handoffs. Pause between phases to inspect the relevant contract.

<a id="checkout-timeline"></a>

<iframe src="diagrams/checkout-timeline.html" title="Interactive checkout deployment timeline" loading="lazy" style="width: 100%; min-height: 29rem;"></iframe>

[Open the timeline in a separate page](diagrams/checkout-timeline.html).
The separate page shows every step when scripts are disabled.

1. Read the baseline of the selected objects. The fixture supplies confirmed
   absences and visible revisions. An unknown observation blocks a checked
   create rather than proving absence.
2. Review the object's identity, owner, desired fields and dependencies.
   Check the [preview](../glossary.rst#term-Preview).
3. Qualify the exact operations for the connected device and carrier. Prepare
   the participants against the reviewed baseline. The coordinator records
   the participant runs and its decision in the [journal](../glossary.rst#term-Journal).
4. Switch the LTM participants before DNS publication. Inspect each
   participant's readback. A Wide IP change takes effect on its writer.
   Other answerers and recursive caches can still serve earlier answers.

[Connected estate transactions](layers.md#estate-transactions)
· [Recover the same run](async-calls.md#recovering-an-admitted-run)

The native fixture exercises the graph and its local rollback. It does not
simulate an HA peer, qualify a live native write or measure DNS propagation.

## Rehearse and interpret results

Install the Python binding. Run the existing [complete program](../../bindings/python/examples/estate/estate.py)
from the root of the source tree or the unpacked Python manual.

```bash
python bindings/python/examples/estate/estate.py deploy fixtures/estate/checkout-rehearsal.json
python bindings/python/examples/estate/estate.py rollback fixtures/estate/checkout-rehearsal.json
```

The first command returns `complete []` and six successful writes in table
order. The second fixture refuses the Wide IP write. It restores the other
five writes in reverse order and returns `rolled_back []`. The empty list
means the fixture has no pending writes.

For a connected uncertain result, keep the same request and journal
identity. Reopen the original run and resolve its attempts. Readback,
attribution and capability determine whether the run can recover or revert.
Do not start a second request to resolve the first one.

### Extend the release to west

The [two-site release fixture](../../fixtures/estate/checkout-two-site-release.json)
adds authority `west` with writer `west-a`, a second listener with the same
native key name, and a DNS server virtual entry for west. Each LTM authority
has blue and green pools. Run:

```bash
python bindings/python/examples/estate/estate.py release fixtures/estate/checkout-two-site-release.json
```

Stage 1 changes east from 100% blue to 95% blue and 5% green. Stage 2 plans
promotion to 100% green on east and west. Compare the returned
`allocations` and `steps`. The result is a release plan. It does not execute
the stages or publish a change to DNS.

## Choose a workload form

Use the preceding map for the native checkout. The other rows below refer
to their own checked fixtures. A template, processor or declaration may
produce different objects from the native graph.

[Compare the six workloads through each deployment phase](diagrams/workload-timeline.html#define).

| Workload form | Input you control | Ownership boundary and evidence |
| --- | --- | --- |
| [Native](#native-typed-workload) | Versioned document, typed components and role placement | Native object keys and properties, plus explicitly qualified entries |
| [Classic iApps](#classic-iapps) | Service name, installed template revision and versioned parameters | Service identity and application folder. Template outputs need separate readback. |
| [iApps LX](#iapps-lx) | Template UUID and revision, processor and versioned input mapping | Allocated block UUID and observed lifecycle. Processor output objects can be unknown. |
| [Built-in Declarative API](#built-in-declarative-api) | One application and its native resource declarations | The application folder and the resources the service confirms |
| [AS3](#as3) | Reviewed tenant in an AS3 declaration and the installed AS3 schema | Tenant partition. Native effects require a reviewed comparison. |
| [FAST](#fast) | Installed template name and its parameters, with a token for each secret | The tenant partition of the AS3 application that the template makes |

### Native typed workload

Use `device.workload` for the checkout YAML. Give the placement and a stable
request ID. During load and preview, examine the three LTM object keys and
the dependency links. For a connected change, use the device's checked
transaction contract. `device.workload_status` reads the resources and entries
in the workload and reports availability without changing an admitted run.

[Python native workload and status](../../bindings/python/docs/reference/adaptor/index.md#plan-onboarding-and-workloads)
· [Native workload and bridge tests](../../crates/control/tests/native_workload.rs)

### Classic iApps

Use an installed template and its reviewed generation. The [fixture](../../crates/control/tests/iapps.rs)
creates a service named `/P/shop` from template `/P/web` at generation 5.
The caller supplies a versioned parameter document, such as a mapping
containing the selected table values. The template interprets those values.
Keep the values in a protected resolver.

<!-- example-links: checkout-iapps-draft -->

```python
from bigip_control.secret import SecretToken

tx = device.iapp_creation(
    "/P/shop", template=("/P/web", 5),
    parameters=SecretToken("iapp-input", version="v1"),
    owner="payments", request_id="create-iapp",
)
```

The classic iApp fixture shows the service identity `/P/shop.app/shop` and
folder `/P/shop.app`. A separate read observes the native pool
`/P/shop.app/pool` under the service. This does not prove that the template
always makes that pool. Service and template inspection expose incomplete
evidence and keep protected inputs out of the report. With strict updates,
ordinary typed writes to service-owned objects are refused.

Review warnings and require qualified submission. Reconfiguration reruns
the reviewed template. Retirement includes its folder and can be
irreversible. When creation loses its reply, a visible service is not enough
to attribute the run. Review the recorded evidence before closing it.

[Device.iapp_creation](../../python-api/api/bigip_control.Device.html#bigip_control.Device.iapp_creation)
· [Complete offline service input example](../../bindings/python/examples/document/read_iapps.py)
· [Engine identity on recovery](execution-contracts.md#leases-claims-and-fences)

### iApps LX

Use the installed block template UUID, its generation and its reviewed local
configuration processor. Supply the complete input mapping as a versioned
secret document. The [creation fixture](../../crates/control/tests/iapps_lx_creation.rs)
starts a block named `shop` from generation 6. The configuration processor
defines the meaning of the inputs.

<!-- example-links: checkout-iapps-lx-draft -->

```python
from bigip_control.secret import SecretToken

tx = device.iapps_lx_creation(
    "shop", template=("91f50c46-cbc2-45cc-a086-e9ef9383eb3e", 6),
    inputs=SecretToken("lx-input", version="v1"),
    owner="payments", request_id="create-lx",
)
```

The create acknowledgement identifies block
`9ec8ded9-3d05-4822-92df-ae6b104a1854`. Readback confirms the allocated
UUID and initially unbound state. Activation, deactivation, input
replacement and deletion have their own checked steps and generation
requirements. The [lifecycle fixture](../../crates/control/tests/iapps_lx.rs)
requires an unbound block before deletion. Absence after a lost reply does
not prove who deleted it. Claim the block by UUID. This evidence does not
name any native listener, pool or partition that its processor creates.

[Device.iapps_lx_creation](../../python-api/api/bigip_control.Device.html#bigip_control.Device.iapps_lx_creation)
· [Complete offline block input example](../../bindings/python/examples/document/read_iapps_lx.py)
· [Review engine inputs](secrets.md#adaptor)

### Built-in Declarative API

Use the built-in `declared` service of the device. Supply the application
name, partition and its native resources. The
[deployment fixture](../../crates/control/tests/declared_workload.rs)
uses partition `P`, application `shop` and pool `web`. Resource names in
this document resolve within the application folder.

<!-- example-links: checkout-declared-draft -->

```python
import json

document = {
    "partition": "P", "name": "shop",
    "resources": [
        {"kind": "tm:ltm:pool", "properties": {"name": "web", "description": "old"}},
    ],
}
tx = device.declared_workload(json.dumps(document), owner="payments", request_id="create-shop")
```

The fixture confirms the application footprint `/P/shop` and reads the
pool at `/P/shop/web`. The baseline selects create or replace. A lost
replacement reply with a matching readback can settle as `satisfied`.
It proves that the target has the desired values. It cannot prove that
this run changed them or grant that run an inverse. A different readback
can keep the earlier attempt in doubt. Retirement is a separate operation.

[Device.declared_workload](../../python-api/api/bigip_control.Device.html#bigip_control.Device.declared_workload)
· [Python declared workload and retirement](../../bindings/python/docs/reference/adaptor/index.md)
· [Read and compare a declaration](../../bindings/python/examples/driver/declared.py)

### AS3

Supply a declaration with the selected tenant and review the schema on the
installed AS3 extension. The [Python document example](../../bindings/python/examples/document/read_as3.py)
parses tenant `shop` and follows service `front` to pool `backend` on
port 8080. It is an offline document read.

The separate [checked AS3 fixture](../../crates/control/tests/as3_workload.rs)
uses tenant `Shop`, application `A1`, and pool `web`. The transaction
compares the reviewed tenant before the deployment:

<!-- example-links: checkout-as3-draft -->

```python
tx = device.as3_workload(document, "Shop", owner="payments", request_id="shop-1")
tx.compare()
preview = tx.preview()
```

Each binding has the same calls. Here `document` is the text of the declaration.
See the [complete Python program](../../bindings/python/examples/adaptor/as3_tenant.py)
and the [rules for a tenant](../guides/managed-appliance.md#deploy-a-tenant-of-as3).

Review the native changes from the AS3 comparison. In the fixture they
include a change to pool members at `/Shop/A1/web` and a proposed delete of
a manually added iRule at `/Shop/A1/by_hand`. The tenant partition is the
ownership boundary. Unrelated contents of that partition can be affected.

The tested public deployment is refused at `bigip.qualify.capability` for
AS3 3.56.0-10. The fixture also tests a revert that compares the tenant again
and stops on a later change. Use installed version, the same tenant and
recorded readback to decide whether a qualified inverse is possible.
Parsing the AS3 source provides neither a ready device draft nor a proof
of the native objects an installed extension will create.

[Engine comparison and ownership](layers.md#engines)
· [Review native write evidence](acceptance-evidence.md)

### FAST

Supply the name of an installed FAST template and its parameters. FAST makes
the AS3 application from them, and AS3 deploys it. Give a secret parameter as
a versioned token:

<!-- example-links: checkout-fast-draft -->

```python
rendered = device.fast_render(definition)
tx = device.fast_workload(rendered, owner="payments", request_id="shop-fast-1")
tx.compare()
preview = tx.preview()
```

The render makes nothing on the device. Review the comparison as for AS3. The
ownership boundary is also the tenant partition, and the other applications in
that tenant stay as AS3 has them. The tested public deployment needs the same
capability record as AS3, and it is refused without one. Readback compares the
stored AS3 application. It does not show which template input made an object.

[Deploy an application of FAST](../guides/managed-appliance.md#deploy-an-application-of-fast)
· [Inspect template parameters offline](../../bindings/python/examples/document/read_fast.py)

## Find workload associations

Use `application::association` to navigate existing configuration. A
`WorkloadId` combines the assigning provider and its workload name. An
`ObjectId` combines a configuration authority and a model key, including any
parent. For example, two pools with the same path on different devices have
different object IDs.

```rust
use bigip_control::application::association::{Lookup, WorkloadId};
use bigip_control::ObjectId;

let workload = WorkloadId::new("service-registry", "checkout");
let objects = estate.workload_associations(&call, Lookup::Workload(workload), &resolver)?;
let pool = ObjectId::new("east", "ltm/pool", "/Shop/backend");
let workloads = estate.workload_associations(&call, Lookup::Object(pool), &resolver)?;
```

Supply a `Resolver` for naming rules, configuration descriptions, an external
registry, or several sources together. Use `Index` for an immutable set of
snapshots with indexed lookups in both directions. Each source reports its
revision, its coverage, and the associations it can substantiate. A partial
source explains what it could not observe. A source that could not be reached
can report partial coverage with no known revision and no matches. Several matched workloads can
share one object. Mark a candidate as ambiguous when its interpretation is
uncertain and retain the reason for review.

The estate verifies that the reply matches the selected endpoint and that
each object belongs to a configured authority. Use the result as discovery
evidence. A checked change requires its own observations, claims, and
admission. The async estate runs a blocking resolver on SDK workers and
offers `workload_associations_async` for a provider with its own async I/O.
Providers receive the read's cancellation and deadline through `Call`.

The [Control Offsite SDK review](https://github.com/bitwisecook/bigip-estate-reference/blob/b8dc6f3e7b704ba7111146fbec9428f62894c577/docs/mock-scale-report.html#sdk)
describes the naming, description and registry acceptance cases. The
[Rust estate fixture](../../crates/control/tests/workload_association.rs)
uses the same lookup contract for all three and verifies that the
relationship evidence leaves claims and device configuration alone.
