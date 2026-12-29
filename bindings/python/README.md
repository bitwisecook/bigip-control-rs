# BIG-IP Python bindings

This PyO3 package reads and changes BIG-IP devices, and reads SCF, UCS and supported
QKView snapshots. `Adaptor.open` takes the drivers of each device. `device.load` gives an
immutable view, and `device.transaction` is the one way to change a device.
`AsyncAdaptor` is the form for asyncio.

Run these commands from the repository root, in an active virtual environment
with maturin. The first command builds and installs the package. The second
command runs its tests.

```sh
maturin develop --manifest-path bindings/python/Cargo.toml
python -m unittest discover -s bindings/python/tests -t bindings/python
```

## Read a snapshot

```python
from bigip_control import Adaptor, Connection
from bigip_control.model import ltm

# Open the archive as a device. Use Connection.https for a live device.
device = Adaptor.open({"east": Connection.file("east.ucs")}).device("east")

# Read the virtual servers with their default pools.
view = device.load(ltm.Virtual, follow=["default_pool"])
virtual = view.all(ltm.Virtual)["/Common/checkout"]

# Each property has a Python type, and a link gives the linked object.
print(virtual.destination.ip, virtual.default_pool.name)
```

- An IPv4 or IPv6 host is a Python `ipaddress` object.
- If the snapshot does not contain the configured default pool, the property raises an
  error. `virtual.links.default_pool` gives its name and the `reason`.
- For an encrypted UCS, pass a `SecretToken` as `passphrase`, and a resolver in
  `Providers.secrets`.

## Change two devices, and revert

`FixtureDevice` simulates a BIG-IP in memory. For a real device, use
`RestDriver(Connection.https(authority, account))` and `Providers.credentials`.

```python
from bigip_control import Adaptor, Connection, Estate, RestDriver, Stage, pool
from bigip_control.transport.fixture import FixtureDevice

# Make two devices in memory. Each has a pool with one member.
sites = {name: FixtureDevice.with_pool("/Common/checkout", [("/Common/web1:80", 1)])
         for name in ("east", "west")}
estate = Estate(Adaptor.open(
    {name: RestDriver(Connection.exchange(site)) for name, site in sites.items()}))

# Set the ratio of the member on both devices in one transaction.
tx = estate.transaction("release-7", Stage("all", ["east", "west"]))
tx.edit_each(lambda authority, device: device.set(
    pool("/Common/checkout"), ["members", "/Common/web1:80", "ratio"], 5))
outcomes = tx.commit(timeout=30)

# Read the ratio from one device, and then undo the change on that device.
print(sites["west"].ratio("/Common/checkout", "/Common/web1:80"))
outcomes["west"].revert()
```

[Manual](docs/index.md) · [Adaptor](docs/adaptor.md)
