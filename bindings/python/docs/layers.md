# How the Python layers fit together

[Python manual](index.md) · [Rust and binding coverage](../../coverage.md)

## Import from the owning layer

Use the estate to decide which authorities take part in a change. The adaptor
gives you a device for one authority. That device owns its reads and drafts.
Import those handles from the adaptor namespace.

```python
from bigip_control.adaptor import Adaptor, Device, Transaction, View
from bigip_control.driver.rest import Route
from bigip_control.model import ltm
```

[Device](../../../python-api/api/bigip_control.adaptor.Device.html#bigip_control.adaptor.Device)
and [Transaction](../../../python-api/api/bigip_control.adaptor.Transaction.html#bigip_control.adaptor.Transaction)
have separate async forms. In an asyncio application,
[AsyncAdaptor](../../../python-api/api/bigip_control.adaptor.AsyncAdaptor.html#bigip_control.adaptor.AsyncAdaptor)
returns an
[AsyncDevice](../../../python-api/api/bigip_control.adaptor.AsyncDevice.html#bigip_control.adaptor.AsyncDevice).
Await its reads and checked execution. Creating a draft is local in either
form. The existing top-level imports give the same types.

`Route` describes a native REST request. `ltm` supplies types for LTM objects.

## From a Python call to a source

Start here when choosing the highest-level API that owns the operation. Read
specific configuration through the [adaptor](../../../docs/glossary.rst#term-Adaptor),
use an [estate](../../../docs/glossary.rst#term-Estate) for placement and
dependency ordering, and use the application layer to plan a staged release.

<a id="python-control-layer-diagram"></a>

<!-- diagram: linked control-layers -->

![Python callers read through the adaptor or submit a checked estate plan through execution. The adaptor projects observations and calls a native driver.](../../../docs/guides/control-layers.svg)

[Architecture and layer contracts](../../../docs/design/layers.md#system-boundaries-and-a-first-read) ·
[Python `Adaptor`](../../../python-api/api/bigip_control.adaptor.Adaptor.html#bigip_control.adaptor.Adaptor) ·
[Python `Estate`](../../../python-api/api/bigip_control.Estate.html#bigip_control.Estate) ·
[Python `Run`](../../../python-api/api/bigip_control.adaptor.Run.html#bigip_control.adaptor.Run)

| Layer | Input | Result |
| --- | --- | --- |
| Driver | A connection or a snapshot path | The reads and writes of one interface. It has no journal and no policy. |
| Adaptor | One driver, or drivers in order, for each authority | A `Device` for each authority. `device.load()` reads typed observations, and `device.transaction()` opens a draft for changes. |
| Estate | A `Manifest` and an authority-to-driver map or fixture | A preview in dependency order, a list of blockers, or the outcome of a transaction. A manifest records writers, site roles, object identities, desired values and the publication dependency. |
| Application | A `Release` with that topology, two revisions, the ingress targets and a strategy | A plan in stages. Each stage has the weights before and after the change at each site, and the ordered estate steps. `Estate(adaptor).transaction` carries out a stage. |

Give the driver details only when you open the adaptor. All the reads and changes of a
device use its drivers. The path, folder and partition are subclasses of `str`. An
endpoint gives a native IP address. It keeps the difference between no route domain or
port and an explicit zero.

- `view.all(ltm.Pool)` and `view.get(ltm.Pool, path)` give typed objects. Their properties
  follow the links to other objects.
- `objects.View.from_observations(view)` gives drafts, which plan a rename or a deletion.
- `ObjectId` gives the identity for an estate. The identity contains the authority,
  partition, kind and path. It has no connection. Thus you can put it in a manifest,
  print it in a diagnostic, or compare it between reads.

If the driver did not read a field, a typed class raises `NotLoadedError`. A field is
`None` only if the driver confirms that it is not set.

For a route that the typed classes do not cover, use
`bigip_control.driver.rest.Route` with the same driver. It returns the native HTTP
status, headers and body. The [REST reference](../../../reference/python/rest/index.html)
gives the request parameters. The
[managed object reference](../../../reference/python/objects/index.html) gives the
component of each object.

## Adaptor to estate

At the adaptor layer, `device.load()` returns a view of observations from a
read. To change one of those objects, open a transaction. `tx.edit()` changes
the draft in memory, `tx.load()` reads the baseline for that draft, and
`tx.preview()` builds the plan locally. A checked commit can send changes
through the configured driver. See the [adaptor guide](adaptor.md#admit-the-change-and-wait-for-its-outcome)
and [`AsyncTransaction.commit()`](../../../python-api/api/bigip_control.AsyncTransaction.html#bigip_control.adaptor.AsyncTransaction.commit)
for how an admitted run continues if its caller stops waiting.

Create a `Manifest` from `Authority`, `ServingPath` and `DesiredObject` instances. A typed
desired value is a `PoolConfiguration`, `ListenerConfiguration`,
`MonitorConfiguration`, `RuleConfiguration` or `DNSConfiguration`. A desired
destination is the same `Endpoint` type that the `destination` property of a virtual
server returns. Give a desired linked object as its identity. The
estate converts these values when you call an operation.

[`bigip_control.estate.Estate.preview()`](../../../python-api/api/bigip_control.estate.Estate.html#bigip_control.estate.Estate.preview)
reads the target and returns the planned steps in dependency order, together
with any read diagnostics. For a fixture, it uses the observations stored in
the fixture. With connected drivers, it reads the devices without changing
them. `check()` and `deploy()` on this helper require a fixture. `check()`
examines the proposed changes and their inverses. `deploy()` reads the
fixture again before applying the changes.

For connected writes, use the native
[`bigip_control.Estate`](../../../python-api/api/bigip_control.Estate.html#bigip_control.Estate)
and its checked transaction. An
[`EstateTransaction.commit()`](../../../python-api/api/bigip_control.EstateTransaction.html#bigip_control.EstateTransaction.commit)
is a synchronous call that can send changes through the adaptor's drivers.
The [layer design](../../../docs/design/layers.md) describes the boundaries
between driver reads, adaptor transactions and estate policy.

The script below can read the desired LTM values from an SCF. Its observations belong
to the isolated fixture.

<a id="python-estate-deploy-example"></a>

<!-- example: source bindings/python/examples/estate/typed_deploy.py -->

```sh
python3 bindings/python/examples/estate/typed_deploy.py --scf fixtures/estate/checkout.scf
```

[Estate verification and compensation](estate-deployment.md)

The fixture uses the same order as a deployment worker. It examines the full plan and
applies the dependencies before the publication. After a refusal, it restores them in
reverse dependency order. The outcome holds the original failure and the objects that
are pending.

A successful check of a fixture qualifies only that fixture. On a connected target,
the writer identity identifies the device. Write permissions and the guarantees at
commit time are separate qualifications.

## Estate to application

The topology of an application release is an estate manifest. An `Ingress` names the
existing traffic decision point and its blue and green targets by object identity. A `Canary`
gives the green weights of each ingress in basis points. `BlueGreen` is a direct
promotion. The application planner gives each stage an estate revision and a typed
allocation. Make sure that a stage is correct before you advance the release.

![After the east canary, a successful promotion sends both sites to green. A refusal restores the earlier weights.](../../../docs/guides/blue-green.svg)

Save this script and pass the two-site release JSON as the first argument.

```python
import json
import sys
from pathlib import Path

from bigip_control import application

# Read a release from a file, and plan its stages. This step changes nothing.
release = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
plan = application.plan(release)
# Show the weight of each target after each stage. A weight of 10,000 is all the traffic.
for stage in plan.stages:
    print(stage.number, "promotion" if stage.promotion else "canary")
    for site, allocation in stage.allocations.items():
        print(site, [(target.target.name, target.basis_points) for target in allocation.after])
```

[Two-site release input](../../../fixtures/estate/checkout-two-site-release.json) · [Commit and revert a canary](stack-examples.md#commit-and-revert-a-canary-on-simulated-devices)
