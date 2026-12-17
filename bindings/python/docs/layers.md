# How the Python layers fit together

[Python manual](index.md) · [Rust and binding coverage](../../coverage.md)

| Layer | Input | Result |
| --- | --- | --- |
| Driver | Connection settings or a snapshot path | An adaptor connection with the read functions of that driver. |
| Adaptor | A qualified path such as `/Common/checkout` | A handle with read-only properties. `virtual.destination.address` is a Python IP address if the destination is an IP address. `virtual.pool` is a pool handle if the driver confirms the link. |
| Estate | A `Manifest` and an authority-to-driver map or fixture | A preview in dependency order, a list of blockers, or the outcome of a transaction. A manifest records writers, site roles, object identities, desired values and the publication dependency. |
| Application | A `Release` with that topology, two revisions, the ingress targets and a strategy | A plan in stages. Each stage has the weights before and after the change at each site, and the ordered estate steps. The package changes traffic only in the fixture. |

Give the driver details only when you build the adaptor. A handle uses the same
driver for its properties and for its linked objects. The path, folder and partition
are subclasses of `str`. An endpoint gives a native IP address. It keeps the
difference between no route domain or port and an explicit zero.

- `pool.members` gives the member names and the optional endpoints.
- `pool.destinations` gives the resolved endpoints.
- `handle.id` gives the identity for an estate. The identity contains the authority,
  partition, kind and path. It has no connection. Thus you can put it in a manifest,
  print it in a diagnostic, or compare it between reads.

If the driver cannot establish a property, the adaptor raises
`ProjectionUnavailableError`. An optional link is `None` only if the driver confirms
that the link does not exist. The reads of pool members and of the monitor policy are
independent. If the driver can establish only the policy, `pool.monitor_policy` gives
a value.

For a route that the managed objects do not cover, select its catalogue path on
`appliance.rest`. That interface returns the native HTTP status, headers and body.
The [REST reference](../../../reference/python/rest/index.html) gives the request
parameters. The [managed object reference](../../../reference/python/objects/index.html)
gives the properties of each kind.

## Adaptor to estate

Create a `Manifest` from `Authority`, `ServingPath` and `DesiredObject` instances. A typed
desired value is a `PoolConfiguration`, `ListenerConfiguration`,
`MonitorConfiguration`, `RuleConfiguration` or `DNSConfiguration`. A desired
destination is the same `Endpoint` type that the `destination` property of a virtual
server returns. Give a desired linked object as its handle or as its identity. The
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

release = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
plan = application.plan(release)
for stage in plan.stages:
    print(stage.number, "promotion" if stage.promotion else "canary")
    for site, allocation in stage.allocations.items():
        print(site, [(target.target.name, target.basis_points) for target in allocation.after])
```

[Two-site release input](../../../fixtures/estate/checkout-two-site-release.json) · [Run promotion and compensation in the fixture](stack-examples.md#traffic-allocation-and-application-releases)
