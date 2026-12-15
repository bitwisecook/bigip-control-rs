# How the Python layers fit together

[Python manual](index.md) · [Rust and binding coverage](../../coverage.md)

| Layer | Input | Result |
| --- | --- | --- |
| Driver | Connection settings or a snapshot path | An adaptor connection with the backend's read capabilities. |
| Adaptor | A qualified path such as `/Common/checkout` | A bound object with read-only properties. `virtual.destination.address` is a Python IP address for an IP destination. `virtual.pool` is a bound pool object when a pool link is confirmed. |
| Estate | A `Manifest` and an authority-to-driver map or fixture | A dependency-ordered preview, preflight blockers, or a transaction outcome. A manifest records writers, site roles, object identities, desired values, and the publication dependency. |
| Application | A `Release` with that topology, revision pair, ingress targets and strategy | A plan whose stages expose per-site before and after weights and ordered estate steps. Built-in traffic execution is isolated in the fixture. |

Keep driver details at construction. An object handle uses the same
driver for its property reads and linked objects. The path, folder and partition
are string-compatible Python types. An endpoint gives a native IP address and
preserves the distinction between an omitted scope or port and explicit zero.
Use `pool.named_members` for member names and optional endpoints, or
`pool.destinations` for the resolved endpoints. Use `handle.id` when
the estate needs an identity. The identity contains authority, partition,
kind and path and carries no connection. It can be used in a manifest,
printed in diagnostics and compared across reads.

The adaptor raises `ProjectionUnavailableError` when the selected driver
cannot establish a requested property. A confirmed missing optional link
is `None`. Pool member and monitor-policy reads are independent. If the
driver can only establish the policy, `pool.monitor_policy` still works.
For an endpoint outside the qualified object projection, bind its
catalogue path on `appliance.rest`. That interface returns native HTTP
status, headers and body. See the [REST reference](../../../reference/python/rest/index.html)
for request parameters and the [managed object reference](../../../reference/python/objects/index.html)
for the available properties by kind.

## Adaptor to estate

Create a `Manifest` with `Authority`, `Site` and `DesiredObject`
instances. Choose `PoolConfiguration`, `ListenerConfiguration`,
`MonitorConfiguration`, `RuleConfiguration` or `DNSConfiguration` for
a typed desired value. A desired destination accepts the same `Endpoint` that a
virtual's destination property returns. A desired linked object can be
specified by its handle or identity. The estate converts those values
at its operation boundary.

`Estate.preview()` returns Python objects for planned steps and read
diagnostics. `Estate.check()` checks the before-state and qualification
of both the change and its required inverse. Deployment rechecks
observations before changing a fixture. Connected writes require an
appliance backend with qualified forward and inverse operations.

The script below can use an SCF to supply desired LTM values. Its fixture
observations belong to the isolated deployment target.

<!-- example: source bindings/python/examples/typed_deploy.py -->

```sh
python3 bindings/python/examples/typed_deploy.py --scf fixtures/estate/checkout.scf
```

[Estate verification and compensation](estate-deployment.md)

The fixture demonstrates the same coordinator order used by a deployment
worker: check the whole plan, apply dependencies before publication,
and restore them in reverse dependency order after a refusal. An outcome
holds the original failure and any objects still pending recovery.
A successful fixture check qualifies only that fixture. On a connected
target, a writer identity identifies the device; write permissions and
commit-time guarantees are separate qualifications.

## Estate to application

An application release uses the estate manifest as its topology.
An `Ingress` names the existing traffic decision point and its blue and
green targets by object identity. A `Canary` describes per-ingress green
weights in basis points. `BlueGreen` describes a direct promotion.
The application planner gives each stage an estate revision and a typed
allocation. Verify a stage before advancing the release.

![After the east canary, a successful promotion sends both sites to green. A refusal restores the earlier weights.](../../../docs/guides/blue-green.svg)

Save this script and pass the two-site release JSON as the first argument.

```python
import json
import sys
from pathlib import Path
from f5orchestrator import application

release = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
plan = application.plan(release)
for stage in plan.stages:
    print(stage.number, "promotion" if stage.promotion else "canary")
    for site, allocation in stage.allocations.items():
        print(site, [(target.target.name, target.basis_points) for target in allocation.after])
```

[Two-site release input](../../../fixtures/estate/checkout-two-site-release.json) · [Run promotion and compensation in the fixture](stack-examples.md#traffic-allocation-and-application-releases)
