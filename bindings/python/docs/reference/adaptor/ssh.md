# Python tmsh driver

[Python adaptor](index.md) · [tmsh command pages](../../../../../reference/python/tmsh/index.html)
[`TmshDriver`](../../../../../python-api/api/bigip_control.TmshDriver.html#bigip_control.TmshDriver) · [`Connection`](../../../../../python-api/api/bigip_control.Connection.html#bigip_control.Connection) · [Adaptor in the architecture](../../../../../docs/design/layers.md#the-adaptor)

## Choose a carrier for the tmsh driver

The tmsh [driver](../../../../../docs/glossary.rst#term-Driver) can send commands over SSH or through a shell over iControl REST. The transport establishes peer trust; the driver prepares the tmsh command and interprets the returned execution evidence.

<a id="ssh-diagram"></a>

<!-- diagram: linked control-layers -->

![The host calls an estate or application layer, which sends the checked plan through execution and the adaptor.](../../../../../docs/guides/control-layers.svg)

```python
# Run tmsh through SSH. The known-hosts file proves the identity of the device.
TmshDriver(Connection.ssh(authority, account, known_hosts))

# Or run tmsh through the HTTPS connection of iControl REST.
TmshDriver(Connection.shell_over_rest(Connection.https(authority, account)))
```

Provide login credentials through `Providers.credentials`. For raw reads and changes,
[use `bigip_control.driver.tmsh`](../../adaptor.md#use-any-tmsh-component).

## Construct a tmsh driver with a pinned host inventory

This example prepares the connection without making a network request. Replace
the account, host and known-hosts path with values from an authorised inventory
before using the driver for a real read.

```python
from bigip_control import Connection, TmshDriver

connection = Connection.ssh("bigip.example.test", "operator", "/etc/ssh/ssh_known_hosts")
driver = TmshDriver(connection)
```

[Use the tmsh driver through the adaptor](../../adaptor.md#use-any-tmsh-component)
