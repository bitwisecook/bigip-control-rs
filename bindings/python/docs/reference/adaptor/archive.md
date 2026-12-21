# Python SCF, UCS and QKView drivers

[Python adaptor](index.md)

```python
from bigip_control import Adaptor, ArchiveDriver, Connection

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

driver = ArchiveDriver(
    Connection.file(path),
    format="ucs",
    passphrase=SecretToken("BIGIP_UCS_PASSPHRASE"),
)
providers = Providers.in_memory().secrets(EnvSecretResolver())
with Adaptor.open({"east": driver}, providers=providers) as adaptor:
    pools = adaptor.device("east").load("ltm/pool")
```

The projection adaptor and connected estate preview also accept an archive driver
and protected providers. Both file and in-memory connections can detect the format
when omitted.

```python
from bigip_control.adaptor import Adaptor as ProjectionAdaptor
from bigip_control.estate import Estate, preview_with_drivers

projection = ProjectionAdaptor(driver=driver, authority="east", providers=providers)
preview = preview_with_drivers(manifest, connections={"east": driver}, providers=providers)
estate = Estate(manifest, {"east": driver}, providers=providers)
```

Pass a string or a path object. The driver reads the configuration snapshot. It has no
identity of a live device. If the coverage of the archive is not complete, the state of
an absent object or property is unknown.

<!-- example: source bindings/python/examples/adaptor/observe.py -->

```sh
python3 bindings/python/examples/adaptor/observe.py /Common/checkout --scf fixtures/checkout.scf
```

[Adaptor.observe](observe.md) reads a managed projection.
[Graph](../../index.md#graph) gives the typed links in an archive.
