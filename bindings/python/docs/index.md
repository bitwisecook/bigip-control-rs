# BIG-IP Python management guide

- [Create an HTTPS virtual server](getting-started/https-virtual.md)
- [Deploy a stage with LTM and GTM](getting-started/estate-release.md)

[Read-only archive drivers](../../../reference/python/archive/index.html)

[Managed adaptor](adaptor.md) · [API and driver coverage](../../coverage.md) · [Preview and rehearse an estate](estate-deployment.md)

[Manual index](../../README.md) · [Source](api/index.rst)

[Build the Sphinx reference locally](../../../docs/native-tools.md#python).

## Read the checkout configuration

Use the adaptor for typed reads. Use an estate or application for work
that spans devices. This example parses a monitor rule and reads the
checked-in SCF fixture. Install the Python package first.

<a id="python-management-diagram"></a>

<!-- diagram: linked control-layers -->

![Python uses the adaptor for reads and a checked estate plan for changes.](../../../docs/guides/control-layers.svg)

<a id="python-guide-quick-start-example"></a>

<!-- example-links: python-guide-quick-start -->

```python
import sys

from bigip_control import Adaptor, Connection, invoke
from bigip_control.model import ltm

# Parse a monitor rule. This call needs no device.
print(invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }"))

# Open a file as a device. Pass the checkout.scf fixture as the first argument.
device = Adaptor.open({"east": Connection.file(sys.argv[1])}).device("east")

# Read the virtual servers, and show the IP address of one of them.
view = device.load(ltm.Virtual)
print(view.all(ltm.Virtual)["/Common/checkout"].destination.ip)
```

`invoke` runs in the Python process and returns an envelope with a result or an error.
The typed views use `ipaddress` values. Save the example as `read_checkout.py`.
Run `python read_checkout.py fixtures/checkout.scf` from the repository root.
The output includes the listener's IPv6 address.

The [managed adaptor](adaptor.md) reads the objects of a device into typed views and
changes them in transactions. The [REST route interface](reference/adaptor/rest.md)
gives the native status, headers and body of any route.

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

## API reference

- [`Endpoint`](endpoint.md)
- [`invoke`](invoke.md)

[Python management examples](stack-examples.md).

## Sample a connection table

Install the package. Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then
run `python sample_connections.py 19960` with your listener port. The sample
contains native IP values and separate counters for the two legs of a connection.

<!-- example: source bindings/python/examples/profile/sample_connections.py -->

[Python API reference](../../../python-api/api/bigip_control.profile.connections.sample_connections.html)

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
runs a plan on a device in memory. `declared.applications`, `declared.application` and
`declared.check` read a device through a `RestDriver`. A `DeclarationError` has the
`reason`, and an `ApplyError` has the `outcome`.

<!-- example: source bindings/python/examples/driver/declared.py -->

[Python API reference](../../../python-api/api/bigip_control.driver.declared.check.html) · [Rules and limits](../../protocol/docs/declared.md)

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
# A resolver has one method. It gets the token, and gives the secret or None.
class VaultSecretResolver:
    def __init__(self, client):
        self.client = client

    def resolve(self, lookup):
        # The text of the token is "path#field".
        path, _, field = lookup.location.partition("#")
        found = self.client.secrets.kv.v2.read_secret_version(
            path, version=lookup.version, raise_on_deleted_version=True)
        return found["data"]["data"].get(field)

providers = Providers(secrets=VaultSecretResolver(client))
# The source of the token selects this resolver.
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

[Python secret resolver](../../../python-api/api/bigip_control.secret.SecretSource.html#bigip_control.secret.SecretSource) · [Rules and limits](../../protocol/docs/secrets.md)

## Use any tmsh component

`bigip_control.driver.tmsh.read` reads any component of tmsh, and a `Writer` changes the device. [Example and rules](adaptor.md#use-any-tmsh-component)

## Write an exchange in Python

To send iControl REST requests with your own HTTP client, make a subclass of
`transport.Exchange` with a `send` method. It gets a `Request` and returns a
`rest.Response`. The library makes the requests, checks the answers and puts the value
of each secret in the request. For operations that use protected values,
configure `Providers.secrets`.

This example uses the `requests` package. Set `BIGIP_HOST`,
`BIGIP_USERNAME` and `BIGIP_PASSWORD`. Set `BIGIP_CA_FILE` for a
private certificate authority. The last call reads pools.

<a id="exchange-example"></a>

<!-- example-links: exchange -->

```python
from os import environ

import requests

from bigip_control import Adaptor, Connection, RestDriver, transport
from bigip_control.model import ltm
from bigip_control.transport import Response

# Send the request the driver prepared.
class SessionExchange(transport.Exchange):
    def __init__(self, session, origin):
        self.session, self.origin = session, origin

    def send(self, request):
        # Send the request one time, and do not follow a redirect.
        answer = self.session.request(
            request.method, self.origin + request.target, data=request.content,
            headers=dict(request.headers), timeout=30, allow_redirects=False)
        return Response(answer.status_code, tuple(answer.headers.items()), answer.content)

# Your client adds the credentials of the device.
session = requests.Session()
session.auth = (environ["BIGIP_USERNAME"], environ["BIGIP_PASSWORD"])
session.verify = environ.get("BIGIP_CA_FILE", True)
exchange = SessionExchange(session, "https://" + environ["BIGIP_HOST"])
with Adaptor.open({"shop": RestDriver(Connection.exchange(exchange))}) as adaptor:
    pools = adaptor.device("shop").load(ltm.Pool)
    print(list(pools.all(ltm.Pool)))
```

Send each request one time. If `send` raises an exception, the library reports that the
result is not known, and the exception is the `__cause__`. Do not log the body of a
request, because it can contain a secret.

The exchange runs in the binding. The REST driver of the library sends its requests
through it.

[Python `Exchange.send`](../../../python-api/api/bigip_control.transport.Exchange.html#bigip_control.transport.Exchange.send)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`python pool_members.py /Common/backend` with the qualified path of the pool. Each
line has the name of a member, its address, its route domain and its port. If the
driver cannot make sure that the collection is complete, the member list is not known
and the script stops.

One load reads the members and the monitor. To print the monitor policy and the
revision too, pass `--with-monitor`.

<!-- example: source bindings/python/examples/adaptor/pool_members.py -->

[Python API reference](../../../python-api/api/bigip_control.Device.html#bigip_control.Device.load)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`python monitor_timing.py /Common/tcp-check`. The script prints the interval, the
timeout and the revision of one read.

<!-- example: source bindings/python/examples/adaptor/monitor_timing.py -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`python virtual_configuration.py /Common/frontend`. One load reads the
listener, the optional pool and the ordered iRules with one revision. An empty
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
