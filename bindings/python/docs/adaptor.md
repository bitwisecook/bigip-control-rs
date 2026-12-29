# Python managed adaptor

[Python manual](index.md) · [Driver coverage](../../coverage.md)

Use `bigip_control.adaptor` to select an authority, read a device and manage
a checked change. Use `bigip_control.model` for typed observations of native
objects and `bigip_control.driver` for native driver calls.

<a id="adaptor-observations-diagram"></a>

<!-- diagram: linked observation-flow -->

![A load supplies starting observations. A draft and the observations feed a preview. Checked execution starts after admission.](../../../docs/guides/observation-flow.svg)

[Architecture and layer contracts](../../../docs/design/layers.md#the-adaptor) · [`Device`](../../../python-api/api/bigip_control.adaptor.Device.html#bigip_control.adaptor.Device) · [`Transaction`](../../../python-api/api/bigip_control.adaptor.Transaction.html#bigip_control.adaptor.Transaction)

## Open an adaptor and change a pool

Open the adaptor with one driver per authority. Select a device, load its
objects into a view and change them through a transaction. The transaction
gives a durable run and its outcome.

```python
from bigip_control import Connection, RestDriver, pool
from bigip_control.adaptor import Adaptor, Providers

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

### Compose drivers and choose read freshness

Use [`ListDriver`](../../../python-api/api/bigip_control.driver.ListDriver.html#bigip_control.driver.ListDriver)
with `rule="ordered"` to compose drivers for one authority. A later driver
can supply fields missing from the first answer. A legacy list or tuple
uses the same rule. Give each protocol driver its own transport.

[Driver routing and carrier contract](../../../docs/design/layers.md#connections-and-drivers) · [Driver glossary](../../../python-api/glossary.html#term-Driver)

Wrap a driver or a list in
[`CachedDriver`](../../../python-api/api/bigip_control.driver.CachedDriver.html#bigip_control.driver.CachedDriver)
for queries that can use older observations. Its age limit is in seconds.
Use [`Device.load_kept()`](../../../python-api/api/bigip_control.Device.html#bigip_control.adaptor.Device.load_kept)
with a per-read limit. The cache uses the shorter limit. Call `device.load()`
for a fresh answer. In asyncio, await either read on
[`AsyncDevice`](../../../python-api/api/bigip_control.AsyncDevice.html#bigip_control.adaptor.AsyncDevice.load_kept).

A local write clears the cache. An outside writer can change the device
while a kept answer is still within its limit. Qualification, readback and
recovery read fresh evidence.

`device.names(ltm.Pool)` reads the key of each pool without its settings.
`names_kept` also permits a kept answer. `view.read_at` is the time of the
oldest answer in a view. `device.caches()` gives a
[`CacheStatus`](../../../python-api/api/bigip_control.driver.CacheStatus.html#bigip_control.driver.CacheStatus)
for each cache. Call `device.clear_caches()` after a change by another program.

If an authority has two drivers of one type, give one of them another `name`.
A view gives the name as the source, and errors and the journal have it.
A recovery needs the name that the run had.

Run the fixture with
`python3 bindings/python/examples/adaptor/compose_drivers.py`.
It reports the tmsh source, then a kept ratio of 2 and a fresh ratio of 3.
It does not contact an appliance.

<a id="python-driver-composition-example"></a>

<!-- example: source bindings/python/examples/adaptor/compose_drivers.py -->

### Load and preview the edits

`tx.edit()` gives you a draft to change in memory. `tx.load()` reads the
baseline for the edited objects. `tx.preview()` builds a plan from the draft
and the current baseline. `tx.qualify()` reads the footprint again and checks
the plan against current conditions. These calls send no changes to BIG-IP.

With `AsyncAdaptor`, `tx.edit()` and `tx.preview()` are still ordinary calls.
Use `await tx.load()` for the baseline read and `await tx.qualify()` for the
fresh qualification. The synchronous adaptor blocks the calling thread.
For I/O from an asyncio loop, use the async adaptor.

### Admit the change and wait for its outcome

`tx.commit(timeout=30)` qualifies the edits, admits a run, and waits for its
outcome. The timeout is in seconds. If it raises `TimeoutError`, check
`error.run` or `tx.run`. If you have a handle, use its `outcome()` to wait
again on the same run. If timeout ends the request before admission, the
request sends no mutation. A provider with `Place.CALLER` runs on the calling
thread, so a synchronous wait with a time limit refuses that provider with
`bigip.wait.caller-place`.

In asyncio, [`await tx.commit()`](../../../python-api/api/bigip_control.AsyncTransaction.html#bigip_control.AsyncTransaction.commit)
also admits a run and waits for its outcome. You can wrap the await in
`asyncio.timeout()`. If the wait is cancelled before admission, this request
ends without sending a mutation. If the run has already been admitted, it
continues. Retrieve the handle from `tx.run` and use
[`await run.outcome()`](../../../python-api/api/bigip_control.AsyncRun.html#bigip_control.AsyncRun.outcome)
to wait for that run again. When you need the handle before waiting for
completion, use
[`await tx.submit()`](../../../python-api/api/bigip_control.AsyncTransaction.html#bigip_control.AsyncTransaction.submit).

The [cancellation and recovery example](../../../python-api/api/bigip_control.AsyncTransaction.html#async-transaction-commit-example)
shows how to cancel the waiter on a simulated device and recover the outcome
from the original run.

### Supply credentials and choose drivers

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
- Use [an ordered driver list](#compose-drivers-and-choose-read-freshness)
  to reach one device through more than one driver. Supply `TmuiDriver(https)`
  as `tmui` on a REST or tmsh driver for items that need the Configuration
  utility.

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

Each device answers `Estate.load`. Use `Estate.load_kept` with `max_age` to permit
answers of the caches.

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

<a id="follow-device-links-example"></a>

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
