# Python SCF, UCS and QKView drivers

[Python adaptor](index.md)
[`ArchiveDriver`](../../../../../python-api/api/bigip_control.ArchiveDriver.html#bigip_control.ArchiveDriver) · [`Connection`](../../../../../python-api/api/bigip_control.Connection.html#bigip_control.Connection) · [Adaptor in the architecture](../../../../../docs/design/layers.md#the-adaptor)

## Read saved configuration as observations

The archive [driver](../../../../../docs/glossary.rst#term-Driver) produces an isolated [view](../../../../../docs/glossary.rst#term-View) from the saved data. Field and object coverage depend on the contents of the snapshot. A missing item in a partial archive cannot prove that the live authority lacks it.

<a id="archive-diagram"></a>

<!-- diagram: linked observation-flow -->

![A device or archive read becomes a view of observations. Draft changes and that evidence feed the preview.](../../../../../docs/guides/observation-flow.svg)

```python
from bigip_control import Adaptor, ArchiveDriver, Connection

# Open the file as a device with the name "east". The library finds the format of the file.
adaptor = Adaptor.open({"east": ArchiveDriver(Connection.file(path))})
device = adaptor.device("east")
```

Pass `format="scf"`, `format="ucs"` or `format="qkview"` to select an archive
format explicitly. The driver detects the format when the argument is omitted.
For an encrypted UCS, pass a `SecretToken` and provide its resolver when opening
the adaptor. The driver asks the resolver when it reads the encrypted data.

```python
from bigip_control import Adaptor, ArchiveDriver, Connection, Providers
from bigip_control.secret import EnvSecretResolver, SecretToken

# Give the name of the passphrase, and not the passphrase itself.
driver = ArchiveDriver(
    Connection.file(path),
    format="ucs",
    passphrase=SecretToken("BIGIP_UCS_PASSPHRASE"),
)
# The resolver reads the passphrase from an environment variable with that name.
providers = Providers.in_memory().secrets(EnvSecretResolver())
with Adaptor.open({"east": driver}, providers=providers) as adaptor:
    # Read the pools. The library opens the archive now.
    pools = adaptor.device("east").load("ltm/pool")
```

The connected estate preview also accepts an archive driver and protected providers.
Both file and in-memory connections can detect the format when omitted.

```python
from bigip_control.estate import Estate, preview_with_drivers

# Show the changes that the manifest needs, in comparison with the archive.
preview = preview_with_drivers(manifest, connections={"east": driver}, providers=providers)
# Or make an estate, which can also check and rehearse the manifest.
estate = Estate(manifest, {"east": driver}, providers=providers)
```

Pass a string or a path object. The driver reads the configuration snapshot. It has no
identity of a live device. If the coverage of the archive is not complete, the state of
an absent object or property is unknown.

<!-- example: source bindings/python/examples/adaptor/observe.py -->

```sh
python3 bindings/python/examples/adaptor/observe.py /Common/checkout --scf fixtures/checkout.scf
```

[Observations](../../adaptor.md#observations) have the state of each field.

## Follow saved links in the checkout archive

From the repository root, open the SCF fixture and load the virtual, its pool
and monitor references. The example also shows the distinction between absent
and unread rules.

```bash
python bindings/python/examples/adaptor/archive.py scf fixtures/archive-objects.scf
```

<!-- example: source bindings/python/examples/adaptor/archive.py -->
