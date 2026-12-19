# Python managed adaptor

[Python manual](index.md) · [Driver coverage](../../coverage.md)

`bigip_control.adaptor` has the operations and the managed values.
`bigip_control.transport` has the driver options.

## Open an adaptor and change a pool

`Adaptor.open` is the front door. Give it a driver, or a list of drivers in
order, for each authority. Each driver goes over a `Connection`. Get the device
of an authority, load objects into a view, and change them through a
transaction. A transaction gives a durable run and its outcome.

```python
from bigip_control import Adaptor, Connection, Providers, RestDriver, pool

https = Connection.https("bigip.example:443", "admin")
providers = Providers.journal("runs").credentials(lambda authority, account: vault.get(account))
adaptor = Adaptor.open({"east-a": RestDriver(https)}, providers)
device = adaptor.device("east-a")
with device.transaction(request_id="change-42") as tx:
    tx.edit(pool("/Common/checkout")).members["web1:80"].ratio = 5
    tx.load()
    print(tx.preview().as_dict())
    outcome = tx.commit(timeout=30)
```

- `AsyncAdaptor` has the same methods with `async def`, for asyncio. Use
  `asyncio.timeout` or a cancellation to end a wait. Async functions of the
  program run on the loop of the call.
- The sync `Adaptor` refuses async functions, and refuses to wait inside a
  running loop. Each sync wait takes `timeout=`, in seconds.
- A limit or a cancellation ends the wait, never the run. The sync form raises
  `TimeoutError`, and its field `run` has the run once it was admitted. Before
  the admission, the request ends and nothing was sent. After it, the run
  continues, `tx.run` gives it, and `run.outcome()` waits again.
- A source of the place `Place.CALLER` runs on the thread of the call, so a
  sync wait with a limit refuses it with the code `bigip.wait.caller-place`.
- A secret field takes a `SecretToken`. `Providers.secrets` has the resolver,
  and only a driver that verifies the device gets the value.
- A connection holds no password. `Connection.https` and `Connection.ssh` ask
  the function of `Providers.credentials` at each login, with the authority and
  the account. `Connection.exchange(driver)` sends through a driver of your
  program, which adds the credentials itself.
- `{"east-a": [TmshDriver(ssh), RestDriver(https)]}` reaches one device
  through more than one driver, in this order. `RestDriver(https,
  tmui=TmuiDriver(https))` writes the items that only the Configuration utility
  writes.

## Check the roles of an account

Give a connection the account of its session. The first `qualify` reads the login
shell and the role in each partition of that user, and refuses an operation
that the role does not permit before anything is sent.

```python
from bigip_control.errors import DeniedError

adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(driver).with_account("tenant-op"))})
tx = adaptor.device("east-a").transaction()
tx.edit(pool("/tenant-a/web")).members["web1:80"].ratio = 5
try:
    tx.commit()
except DeniedError as error:
    print(error.code)  # bigip.access.not-in-role: an operator cannot change a ratio
```

- The roles part of the catalogue gives what each built-in role can change.
- A partition role reads `/Common` and does not change it. It saves only its
  partitions.

## Typed classes for each kind

`bigip_control.model` has one module for each module of the catalogue, such as
`ltm`, `net` and `sys`. Each kind has a class that reads an observation of a
view. Each kind that the library can manage also has an edit class, which
changes it through a transaction.

```python
from bigip_control.model import ltm

view = device.load(keys=[pool("/Common/checkout")])
checkout = ltm.Pool(view.get(pool("/Common/checkout")))
checkout.load_balancing_mode          # "round-robin", or None when it is not set
checkout.members["/Common/web1:80"].ratio

edit = ltm.PoolEdit(tx, checkout.key)
edit.members["/Common/web1:80"].ratio = 5
edit.clear_description()
```

- A field gives `None` when it is not set or is null. A field that the load did
  not read raises `NotLoadedError`, so an absent value never looks empty.
- `ltm.Pool.all_in(view)` gives each pool in a view, by its full path.
- A field takes the name of the catalogue in snake case. A field with the name
  of a member, such as `name`, gets the suffix `_value`. A reserved word gets
  the suffix `_`, such as `class_`.
- Each module builds its classes at import from the compiled catalogue, and
  has a generated stub with the types. The classes have slots and typed
  properties: an assignment to a misspelt field is an error.
- A field that the device sets has no edit. To clear a field, call its
  `clear_` method. An assignment of `None` is an error.
- `bigip-control-generate python <folder>` writes the modules and their
  stubs.

## Change many devices in one transaction

`Estate(adaptor, rules)` is the one surface for more than one device.
`estate.transaction(release, stage)` gives one transaction across the devices
of a stage. Each participant has the request ID `release/stage/authority`.

```python
from bigip_control import Estate, Stage, pool

estate = Estate(adaptor, {"no-drain": lambda authority, preview: None})
tx = estate.transaction("release-7", Stage("canary", ["east-a", "west-a"]))
tx.edit_each(lambda authority, device_tx: device_tx.set(
    pool("/Common/checkout"), ["members", "/Common/web1:80", "ratio"], 5))
previews = tx.preview()
outcomes = tx.commit(timeout=60)
```

- A rule gets the authority and the preview of each device. It returns `None`,
  or the reason of a violation. A violation stops the preview with
  `InvalidError`, and nothing is sent.
- `commit` commits each device in the order of the stage. A participant that
  fails stops the stage with `PartialError`, which has the outcome of each
  device. `outcome.revert()` undoes one participant.

<!-- example: source bindings/python/examples/adaptor/observe.py -->

Select the driver when you build the adaptor. The read calls are the same for all
drivers.

| Driver | Options |
| --- | --- |
| `transport.SCF(path)` | An SCF file. |
| `transport.UCS(path, passphrase=None)` | A UCS archive and its optional passphrase. |
| `transport.QKView(path)` | A supported QKView archive. |
| `transport.IControlRest(host, username, password, port=443, verify_tls=True, timeout=30.0)` | HTTPS credentials and connection settings. The adaptor connects and reads the device identity at construction. |
| `transport.TMSH(transport.SSH(host, username, password, known_hosts, port=22))` | Read through SSH, with the known-hosts file that you give. |
| `transport.TMSH(transport.IControlRest(...))` | Read through the iControl REST utility endpoint. The account must have permission to run the tmsh command. |

## Managed object handles

Get a handle with `appliance.virtual_server(path)`, `appliance.pool(path)`,
`appliance.rule(path)` or `appliance.monitor(path)`. The object path must be fully
qualified. Each handle has an `id` for plans and a `path` to show. To use the
authority name of an estate, pass `authority="east"` to the adaptor.

- `virtual.destination` is an `Endpoint`. An IP address in it is a native
  `ipaddress` value.
- `virtual.pool` is a pool handle on the same connection. It is `None` if the
  driver confirms that the virtual server has no default pool.
- `virtual.rules` gives iRule handles. Each handle has a `source` property.
- `pool.members` gives the name of each member, with its endpoint if the driver
  can resolve it.
- `pool.configured_endpoints` reads the member names as endpoints. Each name must
  be an address or a DNS name.
- `pool.monitor_policy` and `pool.members` are independent reads.
- `monitor.interval` and `monitor.timeout` are integers in seconds.

Each access to a property is a read through the adaptor. If the driver cannot
establish the value, the property raises `ProjectionUnavailableError`. The error
holds the object identity, the requested property and the observation state.

## Use any tmsh component

`Adaptor.tmsh` reads any component, and a `bigip_control.driver.tmsh.Writer` changes the device. The
example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.
Run `python tmsh_change.py /Common/web "Web service"`.

<!-- example: source bindings/python/examples/driver/tmsh_change.py -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- A list or a tuple in the arguments is a list or a group of settings. A `SecretToken` is the
  place for a secret, and only SSH accepts it.
- `transaction` sends commands together or not at all, `merge` sends configuration text such
  as an iRule, and `edit` gives the text of one object to your function.
- A `ChangeError` has the `delivery`, which tells how far the change came.
- `tmsh.read` reads without an adaptor.

[Python API reference](../../../python-api/api/bigip_control.driver.tmsh.Writer.html) · [Rules and limits](../../protocol/docs/tmsh.md)

## Object support

| Object | Entry point | Native Python view |
| --- | --- | --- |
| Virtual server | `virtual_server(path)` | An endpoint, an optional linked pool and ordered iRule handles. |
| Pool | `pool(path)` | Named members with optional endpoints, and the monitor policy, in independent reads. |
| iRule | `rule(path)` | Source text. |
| TCP monitor | `monitor(path)` | Interval and timeout in seconds. |
| DNS pool | `dns_pool(path)` | Record type and server-qualified member names from configuration snapshots. |
| Wide IP | `wide_ip(path)` | Record type and linked DNS pools from configuration snapshots. |
| DNS server virtual, profile, WAF policy, firewall policy | `reference(kind, path)` | An identity for manifests and diagnostics. The drivers do not read its properties. |

## Native REST routes

With an iControl REST driver, select a catalogue route with
`appliance.rest[template]`. Call `get`, `head` or `options` with the path
parameters of the route. The response has the status, the headers, the bytes and
the decoded JSON.

<!-- example: rest Python -->

## Observation API

- `ObjectId` contains an authority, a kind in catalogue form, such as `ltm/pool`,
  and a qualified name. Its `partition` is the first folder of the name.
- `Observation` contains a typed `ObservationState`, an optional revision and
  owner, and a dictionary of the requested fields. Its `destination` is the same
  native `Endpoint` as in the graph API, with `ipaddress` values for IP addresses.
- `DriverError` has the diagnostic in its message. Its `code` is an [error code of
  the binding protocol](../../protocol/docs/README.md#errors). It also has
  `classification` and `delivery` if the REST layer supplies them.

The [driver coverage table](../../coverage.md) lists the properties that each
driver supports. If a projection is not available, the state is
`ObservationState.UNKNOWN`.
