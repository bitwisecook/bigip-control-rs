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

# Describe the connection. It has no password.
https = Connection.https("bigip.example:443", "admin")
# The journal records each run. The function gives the password at each login.
providers = Providers.journal("runs").credentials(lambda authority, account: vault.get(account))
adaptor = Adaptor.open({"east-a": RestDriver(https)}, providers)
device = adaptor.device("east-a")
# Change the ratio of a member. The preview shows the change, and the commit makes it.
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

# Name the account of the session, so that the library can read its roles.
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

`bigip_control.model` has one module for each module of the catalogue, such as `ltm`,
`net` and `sys`. Each kind has a class, and each field is a property with a Python type.
A link is a property that gives the linked object. Thus you go from a virtual server to
its certificate with attributes only.

<!-- example: source bindings/python/examples/adaptor/certificate_path.py -->

The view gives the objects of a class, and a transaction edits them:

```python
from bigip_control.model import ltm

# Read the pool. One load reads its members too.
view = device.load(ltm.Pool, "/Common/checkout")
checkout = view.get(ltm.Pool, "/Common/checkout")

# Read the fields. A number is an int, and a switch is a bool.
print(checkout.min_active_members)
print(checkout.members["/Common/web1:80"].ratio)

# Change the pool in a transaction. The device does not change before the commit.
with device.transaction() as tx:
    edit = tx.edit(checkout)
    edit.members["/Common/web1:80"].ratio = 5
    edit.clear_description()
    tx.commit(timeout=30)
```

- `view.all(ltm.Pool)` gives each pool by its full path. `view.get(ltm.Pool, path)` gives
  one pool, or `None` if the device does not have it.
- A field gives `None` when it is not set. A field that the load did not read raises
  `NotLoadedError`. If the source cannot give a field, the property raises an error too.
  Thus an absent value never looks empty.
- A link raises `NotLoadedError` if the load did not follow it. Name the link in `follow`,
  or use `links`, which gives the name without the object: `server.links.default_pool.name`.
- `used_by` gives the objects that have a link to this object.
- A field takes the name of the catalogue in snake case. A field with the name of a
  member, such as `name`, gets the suffix `_value`. A reserved word gets the suffix `_`,
  such as `class_`.
- A field with a fixed set of words has an enumeration, such as `ltm.VirtualSourcePort`. A
  word that the library does not know stays a value of it, with `is_known` false.
- A field that the device sets has no edit. To clear a field, call its `clear_` method. An
  assignment of `None` is an error.
- Each module has a generated stub, so an editor and a type checker know each property.
  `bigip-control-generate python <folder>` writes the modules and the stubs.

## Use a cache and a list of drivers

A cache and a list are drivers too, so they nest in any order:

| Tree | Use |
| --- | --- |
| `DriverList([rest, tmsh])` | A read uses the first driver that answers. The next driver gives the fields that the first does not give, and answers if a request to the first was not sent. A write goes through the first driver that can carry it. |
| `CachedDriver(driver, max_age=timedelta(minutes=5))` | `Device.load` and `Device.names` can give an answer that the cache kept. |
| `DriverList([CachedDriver(rest, age), tmsh])` | Only the answers of iControl REST are kept. |
| `CachedDriver(DriverList([rest, tmsh]), age)` | The joined answers are kept. |

This program puts a cache in front of a list:

<!-- example: source bindings/python/examples/adaptor/cached_drivers.py -->

- **A cache is your choice.** Without one, nothing is kept. You give the maximum age, and
  the memory if 64 MiB is not right. The data is in memory only, and secret values are not
  in it.
- **A write never uses a cache.** A transaction, its readback, an adoption and a recovery
  read from the device. Each write, file transfer and ConfigSync push of this adaptor
  empties the caches of all its devices. While a write runs or is in doubt, the caches of
  its device give nothing.
- **A cache does not see a change by another program,** such as the Configuration utility
  or a ConfigSync that starts on a peer. Give `load`
  a shorter `max_age`, or `timedelta(0)` for an answer of the device. `Device.clear_caches`
  empties the caches.
- **A view can have answers of different ages.** `View.read_at` gives the time of the oldest one.
- **An archive does not go into a cache.** The driver opens the file one time, so open a
  new adaptor for a file that changed.
- **All drivers of a list must reach one device.** The list compares the version, the build
  and the base MAC before it uses a second driver, and before each write. If they are
  different, the code is `bigip.device.identity-changed`. If the account of a driver cannot
  see the base MAC, that driver cannot write in a list. The code is
  `bigip.device.identity-unknown`.
- **Each driver has a name,** such as `rest` or `tmsh`, and the journal keeps the name for
  each change. Give a second driver of the same type a name with `name=`. A recovery uses
  the driver with that name. A cache and a list have no name.

## Read what a device permits

A load fails if the device refuses one of the kinds. With `partial=True`, the load keeps
the kinds that the device gives. `view.refused` has the error of each other kind, and a
read of such a kind raises that error.

```python
from bigip_control import Estate
from bigip_control.model import ltm

# Show the name and the version of the device, and the role of the account.
print(device.identity())
print(device.access())

# Read two kinds. Keep the pools if the role does not permit the iRules.
view = device.load([ltm.Pool, ltm.Rule], partial=True)
for kind, error in view.refused.items():
    print(kind, error.code)

# Read the pools of each device. A device that does not answer gives its error.
for authority, found in Estate(adaptor).load(ltm.Pool).items():
    if isinstance(found, Exception):
        print(authority, found)
    else:
        print(authority, len(found.all(ltm.Pool)))
```

## Change many devices in one transaction

`Estate(adaptor, rules)` is the one surface for more than one device.
`estate.transaction(release, stage)` gives one transaction across the devices
of a stage. Each participant has the request ID `release/stage/authority`.

```python
from bigip_control import Estate, Stage, pool

# This rule accepts each change. A rule of yours returns the reason of a violation.
estate = Estate(adaptor, {"no-drain": lambda authority, preview: None})
# Put the same change on two devices into one transaction.
tx = estate.transaction("release-7", Stage("canary", ["east-a", "west-a"]))
tx.edit_each(lambda authority, device_tx: device_tx.set(
    pool("/Common/checkout"), ["members", "/Common/web1:80", "ratio"], 5))
# Show the change of each device, and then commit one device after the other.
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

`device.load(ltm.Virtual, name, follow=["default_pool"])` reads an object with the objects
that it links to. Without a name, it reads all the objects of the kind. You can give a
connection in place of a driver, and the library selects the driver for it. The read calls
are the same for all drivers.

<!-- example: source bindings/python/examples/adaptor/observe.py -->

| Driver | Options |
| --- | --- |
| `ArchiveDriver(Connection.file(path))` | An SCF file. |
| `ArchiveDriver(Connection.file(path), format="qkview")` | A supported QKView archive. |
| `RestDriver(Connection.https(authority, account, verify_tls=True, ca_file=None, ca_pem=None))` | HTTPS to iControl REST. Supply login credentials through `Providers.credentials`. |
| `TmshDriver(Connection.ssh(authority, account, known_hosts))` | Read through SSH, with the known-hosts file that you give. |
| `TmshDriver(Connection.shell_over_rest(Connection.https(authority, account)))` | Read through the iControl REST utility endpoint. The account must have permission to run the tmsh command. |

## Observations

`view.observation(key)` gives an `Observation`: the state of one object in one read. The
`observation` property of a typed object gives the same. Use it when you need the state of
a field, and use the typed classes for all else.

- `presence` is `"present"`, `"absent"` or `"unknown"`. A driver says `"absent"` only if
  it can prove it.
- `revision` is the generation of the object, if the driver supplies one.
- `field(name)` gives a `FieldState` for a name of the catalogue, such as
  `load-balancing-mode`. Its `state` is `"known"`, `"null"`, `"unset"`, `"opaque"` or
  `"unread"`. Read its `value` only when the state is `"known"` or `"opaque"`.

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
