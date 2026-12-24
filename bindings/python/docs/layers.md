# How the Python layers fit together

[Python manual](index.md) · [Rust and binding coverage](../../coverage.md)

| Layer | Input | Result |
| --- | --- | --- |
| Driver | A connection or a snapshot path | The reads and writes of one interface. It has no journal and no policy. |
| Adaptor | One driver, or drivers in order, for each authority | A `Device` for each authority. `device.load` gives an immutable view of typed observations, and `device.transaction` changes them. |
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

Create a `Manifest` from `Authority`, `ServingPath` and `DesiredObject` instances. A typed
desired value is a `PoolConfiguration`, `ListenerConfiguration`,
`MonitorConfiguration`, `RuleConfiguration` or `DNSConfiguration`. A desired
destination is the same `Endpoint` type that the `destination` property of a virtual
server returns. Give a desired linked object as its identity. The
estate converts these values when you call an operation.

`Estate.preview()` returns Python objects for the planned steps and the read
diagnostics. `Estate.check()` examines the state before the change. It also makes sure
that the change and its inverse are qualified. A deployment reads the observations
again before it changes a fixture. A write to a device must have a backend with
qualified forward and inverse operations. No driver in this package has one.

The script below can read the desired LTM values from an SCF. Its observations belong
to the isolated fixture.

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
