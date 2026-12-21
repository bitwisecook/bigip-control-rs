# BIG-IP Python management guide

[Read-only archive drivers](../../../reference/python/archive/index.html)

[Managed adaptor](adaptor.md) · [API and driver coverage](../../coverage.md) · [Preview and rehearse an estate](estate-deployment.md)

[Manual index](../../README.md) · [Source](api/index.rst)

[Build the Sphinx reference locally](../../../docs/native-tools.md#python).

```python
import sys
from bigip_control import Graph, invoke

# Pass the checkout.scf fixture as the first argument.
response = invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }")
print(response)
graph = Graph.from_archive(sys.argv[1], format="scf", authority="east")
print(graph.virtual_server("/Common/checkout").destination.address)
```

`invoke` runs in the Python process and returns an envelope with a result or an error. The typed graph uses `ipaddress` values. `FixtureRollout` runs promotion and rollback in memory. The [package README](../README.md) has the fixture example.

The [managed adaptor](adaptor.md#managed-object-handles) gives handles for virtual
servers, pools, iRules, monitors and DNS objects. The
[REST route interface](reference/adaptor/rest.md) gives the native status, headers
and body on the same connection.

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

Run one version 1 request and return its response envelope.

## `Graph`

`from_archive(path, *, format, authority=Ellipsis, passphrase=None)`

Open a supported archive and read its configuration members into a graph.

`from_scf(source, *, authority=Ellipsis)`

Build an immutable view of the configuration text.

`pool_link(virtual_server)`

Return the link to the configured default pool, also if the link is unresolved.

`pool_links(virtual_server)`

Return the pool links of the virtual server and of its iRules and policies.

`pools(virtual_server)`

Return each resolved pool one time, in the order of its first link.

## `FixtureRollout`

`apply(*, reject_site=None, fail_verification_site=None)`

Apply one stage. The rollout advances to the next stage only after the verification of the current stage.

`from_json(manifest)`

Prepare a release on a simulated estate with all traffic on blue.

`rollback()`

Restore the allocation from the start of the current stage and report the pending objects.

## Graph example

This script reads an SCF configuration from a string.

```python
from bigip_control import Graph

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

The [package README](../README.md) shows archive reads, and promotion in stages with compensation.

[Python management examples](stack-examples.md).

## Sample a connection table

Install the package. Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then
run `python sample_connections.py 19960` with your listener port. The sample
contains native IP values and separate counters for the two legs of a connection.

<!-- example: source bindings/python/examples/profile/sample_connections.py -->

[Python API reference](../../../python-api/api/bigip_control.adaptor.Adaptor.html#bigip_control.adaptor.Adaptor.sample_connections)

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`python declared.py /Common/shop`.

`declared.plan` opens no connection. `Plan.inverse` gives the plan that goes back.
Use a checked workload transaction to change an application.
[Python workload transaction](reference/adaptor/index.md#plan-onboarding-and-workloads)

`declared.compare` compares a declaration with a saved response. `declared.rehearse`
runs a plan on a device in memory. A `DeclarationError` has the `reason`, and an
`ApplyError` has the `outcome`.

<!-- example: source bindings/python/examples/driver/declared.py -->

[Python API reference](../../../python-api/api/bigip_control.adaptor.Adaptor.html#bigip_control.adaptor.Adaptor.check_declared) · [Rules and limits](../../protocol/docs/declared.md)

## Use secrets

Register a resolver with `Providers.secrets` and stage the field with
`Transaction.secret`. The preview contains the token. The verified REST driver
gets the value when the transaction sends the change and verifies protected readback.

Set `BIGIP_JOURNAL` to the journal directory. Run
`python write_secret.py ltm/monitor/http /Common/probe password checkout-probe`
to preview the change. Add `--apply` to accept the irreversible step and commit it.

<!-- example: source bindings/python/examples/secret/write_secret.py -->

A resolver is an object with a `resolve` method, or a function. It returns a `str`,
`bytes` or a `SecretValue`, or `None` if it does not have the secret. This one reads
Vault with the `hvac` package:

```python
class VaultSecretResolver:
    def __init__(self, client):
        self.client = client

    def resolve(self, lookup):
        path, _, field = lookup.location.partition("#")
        found = self.client.secrets.kv.v2.read_secret_version(
            path, version=lookup.version, raise_on_deleted_version=True)
        return found["data"]["data"].get(field)

providers = Providers(secrets=VaultSecretResolver(client))
token = SecretToken("shop/probe#password", source="vault")
```

A token with a path needs a `source`. The resolver gets it in `lookup.source`.

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent` takes a resolver for each kind of source in the map, and
`for_application` gives the resolver for a driver. The next example makes sure that an
agent can supply the secrets of a plan. It shows the size of each value, or the reason
for a refusal.

Run `python agent_secrets.py agent.toml manifest.json`.

<!-- example: source bindings/python/examples/secret/agent_secrets.py -->

A `SecretValue` clears its memory at the end of a `with` block. `reveal` returns a
`str`, and Python cannot clear that copy.

[Python API reference](../../../python-api/api/bigip_control.secret.html) · [Rules and limits](../../protocol/docs/secrets.md)

## Use any tmsh component

`Adaptor.tmsh` reads any component of tmsh, and a `bigip_control.driver.tmsh.Writer` changes the
device. [Example and rules](adaptor.md#use-any-tmsh-component)

## Write an exchange in Python

To send iControl REST requests with your own HTTP client, make a subclass of
`transport.Exchange` with a `send` method. It gets a `Request` and returns a
`rest.Response`. The library makes the requests, checks the answers and puts the value
of each secret in the request, from the `secrets` of your exchange.

```python
class SessionExchange(transport.Exchange):
    def __init__(self, session, origin, secrets=None):
        self.session, self.origin, self.secrets = session, origin, secrets

    def send(self, request):
        answer = self.session.request(
            request.method, self.origin + request.target, data=request.content,
            headers=dict(request.headers), timeout=30, allow_redirects=False)
        return Response(answer.status_code, tuple(answer.headers.items()), answer.content)

session = requests.Session()
session.auth = (user, password)
exchange = SessionExchange(session, "https://bigip.shop.example", EnvSecretResolver())
adaptor = Adaptor.open({"shop": RestDriver(Connection.exchange(exchange))})
```

Send each request one time. If `send` raises an exception, the library reports that the
result is not known, and the exception is the `__cause__`. Do not log the body of a
request, because it can contain a secret.

The exchange runs in the binding. The REST driver of the library sends its requests
through it.

[Python API reference](../../../python-api/api/bigip_control.transport.Exchange.html)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`python pool_members.py /Common/backend` with the qualified path of the pool. Each
named member has a link to its pool, and an optional address, route domain and
port. If the adaptor cannot make sure that the collection is complete, it raises an
error.

To read the members and the monitor policy in one typed observation, pass
`--with-monitor`. The script then calls `ManagedPool.read_configuration`.

<!-- example: source bindings/python/examples/adaptor/pool_members.py -->

[Python API reference](../../../python-api/api/bigip_control.adaptor.ManagedPool.html#bigip_control.adaptor.ManagedPool.members)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`python monitor_timing.py /Common/tcp-check`. The timing object contains the
interval, the timeout and the revision of one read.

<!-- example: source bindings/python/examples/adaptor/monitor_timing.py -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`python virtual_configuration.py /Common/frontend`. The managed read returns the
listener, the optional pool and the ordered iRule links with one revision. An empty
iRule list and an unset pool are valid results.

To read through tmsh on the HTTPS connection, run
`python virtual_configuration.py /Common/frontend --tmsh`.

<!-- example: source bindings/python/examples/adaptor/virtual_configuration.py -->

## Follow linked objects and plan changes

Each object has links to the objects that it uses, and `used_by` gives the objects
that use it. `device.load` reads linked objects into an immutable view.
`objects.View.from_observations` provides typed objects and drafts for that view.
`draft.preview()` puts the planned changes in order without writing to the device.

Run `python objects.py` with the path of `checkout.conf` from `fixtures/objects`.
Without a path, the script reads the device in `BIGIP_HOST` through iControl REST.
Change the names in the example to your own names.

A rename changes each link to the object. You cannot delete an object that is in use.
The error lists its users. A read from a live device cannot prove that an object is
unused. Thus, plan deletions from a UCS archive or from the full configuration as text.

<!-- example: source bindings/python/examples/model/objects.py -->
