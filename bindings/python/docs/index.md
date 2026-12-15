# BIG-IP Python management guide

[Read-only archive drivers](../../../reference/python/archive/index.html)

[Managed adaptor](adaptor.md) · [API and driver coverage](../../coverage.md) · [Preview and rehearse an estate](estate-deployment.md)

[Manual index](../../README.md) · [Source](api/index.rst)

[Build the Sphinx reference locally](../../../docs/native-tools.md#python).

```python
import sys
from f5orchestrator import Graph, invoke

# Pass the checkout.scf fixture as the first argument.
response = invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }")
print(response)
graph = Graph.from_archive(sys.argv[1], format="scf", authority="east")
print(graph.virtual_server("/Common/checkout").destination.address)
```

`invoke` runs in-process and returns a result or error envelope. The typed graph uses Python ipaddress values. FixtureRollout supports promotion and rollback entirely in memory. See the package README for the fixture example.

Use the [managed adaptor](adaptor.md#managed-object-handles) for
bound virtual servers, pools, rules, monitors and DNS objects. The
[REST route interface](reference/adaptor/rest.md) preserves native
status, headers and body on the same connection.

[How the adaptor, estate and application layers fit together](layers.md)

## Reference manuals

- [iControl REST routes and methods](../../../reference/python/rest/index.html)
- [tmsh commands and topics](../../../reference/python/tmsh/index.html)
- [Managed BIG-IP objects](../../../reference/python/objects/index.html)
- [Adaptor and drivers](reference/adaptor/index.md)
- [Estate previews and transactions](reference/estate/index.md)
- [Application releases](reference/application/index.md)
- [iRule replay and disassembly](profiling.md)

## `invoke(operation: str, input_data: object) -> dict[str, object]`

Execute a version 1 request and return its response envelope.

## `Graph`

`from_archive(path, *, format, authority=Ellipsis, passphrase=None)`

Open a supported archive and project its configuration members.

`from_scf(source, *, authority=Ellipsis)`

Build an immutable view of the supplied configuration text.

`pool_link(virtual_server)`

Inspect the configured default pool reference, including unresolved links.

`pool_links(virtual_server)`

Follow visible pool links through the virtual and its rules or policies.

`pools(virtual_server)`

Return distinct resolved pools, in first-link order.

## `FixtureRollout`

`apply(*, reject_site=None, fail_verification_site=None)`

Apply the current stage, advancing after a verified previous stage.

`from_json(manifest)`

Prepare a release over a simulated all-blue estate.

rollback()

Compensate the current stage and report any unresolved objects.

## Graph example

Run this script to inspect an inline SCF configuration.

```python
from f5orchestrator import Graph

graph = Graph.from_scf("""
ltm pool /Common/backend {
    monitor min 1 of { /Common/tcp /Common/https }
    members { /Common/192.0.2.20:8443 { } }
}
ltm virtual /Common/checkout {
    destination /Common/[2001:db8::10%0]:any
    pool /Common/backend
}
""", authority="east")
vs = graph.virtual_server("/Common/checkout")
pool = graph.pool("/Common/backend")
assert vs.pool.path == pool.path
```

## API reference

- [`Endpoint`](endpoint.md)
- [`FixtureRollout`](fixture-rollout.md)
- [`Graph`](graph.md)
- [`GraphObject`](graph-object.md)
- [`ManagedObjectId`](managed-object-id.md)
- [`Pool`](pool.md)
- [`PoolLink`](pool-link.md)
- [`PoolMember`](pool-member.md)
- [`PoolMonitorMode`](pool-monitor-mode.md)
- [`PoolMonitorPolicy`](pool-monitor-policy.md)
- [`RolloutMode`](rollout-mode.md)
- [`RolloutOutcome`](rollout-outcome.md)
- [`TrafficWeights`](traffic-weights.md)
- [`UnresolvedReferenceError`](unresolved-reference-error.md)
- [`VirtualServer`](virtual-server.md)
- [`WriteReceipt`](write-receipt.md)
- [`invoke`](invoke.md)

See the [fixture walkthrough](../README.md) for archive reads and staged promotion with compensation.

[Python management examples](stack-examples.md).

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`python sample_connections.py 19960` with your listener port after
installing the SDK. The sample contains native IP values and separate
counters for the two legs.

<!-- example: source bindings/python/examples/sample_connections.py -->

[Python API reference](../../../python-api/api/f5orchestrator.adaptor.Adaptor.html#f5orchestrator.adaptor.Adaptor.sample_connections)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`python pool_members.py /Common/backend` with the qualified pool
path. Named members retain their pool and optional address, route domain
and port. The adaptor returns an error when the collection cannot be verified.

Pass `--with-monitor` to call `ManagedPool.read_configuration` and read the members
and structured monitor policy in a single typed observation.

<!-- example: source bindings/python/examples/pool_members.py -->

[Python API reference](../../../python-api/api/f5orchestrator.adaptor.ManagedPool.html#f5orchestrator.adaptor.ManagedPool.named_members)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`python monitor_timing.py /Common/tcp-check`. The timing object
retains the configured interval, timeout and revision together.

<!-- example: source bindings/python/examples/monitor_timing.py -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Run
`python virtual_configuration.py /Common/frontend`.
The managed read returns the listener, optional pool and ordered iRule links
with a single revision. The REST driver requires all three fields to be
present. An explicit empty iRule list and an unset pool are valid results.

Run `python virtual_configuration.py /Common/frontend --tmsh` to read through tmsh over HTTPS.

<!-- example: source bindings/python/examples/virtual_configuration.py -->

## Follow linked objects and plan changes

Every object links to the others it uses, and `used_by` gives what uses it. `Adaptor.load` reads
them into a view that never changes. A draft holds changes to it, and `plan` puts them in a safe order.
Nothing here writes to a device.

Run `python objects.py` with the path of `checkout.conf` from `fixtures/objects`.
Without a path, it reads the device in `BIGIP_HOST` over iControl REST.
Change the names in the example to your own.

A rename reaches every user of the object. An object that is in use cannot be deleted, and the error lists its users. A live device never proves that an object is unused, so plan deletions from a UCS archive or the whole configuration as text.

<!-- example: source bindings/python/examples/objects.py -->
