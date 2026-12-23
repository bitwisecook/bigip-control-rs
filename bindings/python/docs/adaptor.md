# Python managed adaptor

[Python manual](index.md) · [Driver coverage](../../coverage.md)

`bigip_control` has the adaptor, the connections and the drivers. `bigip_control.model`
has the typed classes of the objects, and `bigip_control.driver` has the raw calls of
each driver.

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
- The certificate of a device must come from a public certificate authority.
  The `ca_file` or `ca_pem` of `Connection.https` gives your own authorities,
  such as that of your company, as a PEM file or PEM text. Then only those are
  trusted. The first call fails with the code `bigip.transport.certificate` if
  the certificate is not from them, or does not have the name or the address
  that you connect to in its subject alternative name. The certificate that a
  new BIG-IP makes for itself normally does not have it, so give the device its
  own certificate first.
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

## Read an object and follow its links

`device.load(kind, name, follow=["default-pool"])` reads an object with the objects that
it links to. Without a name, it reads all the objects of the kind. Select the driver when
you open the adaptor. The read calls are the same for all drivers.

<!-- example: source bindings/python/examples/adaptor/observe.py -->

| Driver | Options |
| --- | --- |
| `ArchiveDriver(Connection.file(path))` | An SCF file. |
| `ArchiveDriver(Connection.file(path), format="qkview")` | A supported QKView archive. |
| `RestDriver(Connection.https(authority, account, verify_tls=True, ca_file=None, ca_pem=None))` | HTTPS to iControl REST. Supply login credentials through `Providers.credentials`. |
| `TmshDriver(Connection.ssh(authority, account, known_hosts))` | Read through SSH, with the known-hosts file that you give. |
| `TmshDriver(Connection.shell_over_rest(Connection.https(authority, account)))` | Read through the iControl REST utility endpoint. The account must have permission to run the tmsh command. |

## Observations

`View.get(key)` gives an `Observation`: the state of one object in one read.

- `presence` is `"present"`, `"absent"` or `"unknown"`. A driver says `"absent"` only if
  it can prove it.
- `revision` is the generation of the object, if the driver supplies one.
- `field(name)` gives a `FieldState` for a name of the catalogue, such as
  `load-balancing-mode`. Its `state` is `"known"`, `"null"`, `"unset"`, `"opaque"` or
  `"unread"`. Read its `value` only when the state is `"known"` or `"opaque"`.
- `bigip_control.model.parse_monitor_policy` parses the `monitor` field of a pool.

The next program reads an object of any kind. Its first argument is `rest`, `ssh`,
`shell` (tmsh over HTTPS) or the filename of a snapshot. Run
`python object.py rest ltm/pool /Common/web`.

<!-- example: source bindings/python/examples/adaptor/object.py -->

## Use any tmsh component

`bigip_control.driver.tmsh.read` reads any component, and a `Writer` changes the device. Both
take a `TmshDriver`, and `Providers` for its password. The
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
- These are the raw calls of the driver. They have no journal, no preview and no readback. For a
  checked change, use a transaction.

[Python API reference](../../../python-api/api/bigip_control.driver.tmsh.Writer.html) · [Rules and limits](../../protocol/docs/tmsh.md)

## Native REST routes

`bigip_control.driver.rest.Route` puts a route template of the catalogue on a
`RestDriver`. Call `get`, `head` or `options` with the path parameters of the route.
The response has the status, the headers, the bytes and the decoded JSON.

<!-- example: source bindings/python/examples/driver/inspect_rest.py -->

## Errors

Each failure is a `BigipError` of `bigip_control.errors`. Its class gives the kind of
failure, and `code` is an [error code of the
library](../../protocol/docs/README.md#errors). `delivery` tells how far a request came.
If your own exchange or credentials function raised the failure, its exception is the
`__cause__`.

The [driver coverage table](../../coverage.md) lists what each driver supports. A field
that a driver cannot read has the state `"unread"`.
