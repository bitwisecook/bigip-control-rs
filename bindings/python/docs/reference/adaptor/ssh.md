# Python tmsh driver

[Python adaptor](index.md) · [tmsh command pages](../../../../../reference/python/tmsh/index.html)

```python
# Run tmsh through SSH. The known-hosts file proves the identity of the device.
TmshDriver(Connection.ssh(authority, account, known_hosts))

# Or run tmsh through the HTTPS connection of iControl REST.
TmshDriver(Connection.shell_over_rest(Connection.https(authority, account)))
```

Provide login credentials through `Providers.credentials`. For raw reads and changes,
[use `bigip_control.driver.tmsh`](../../adaptor.md#use-any-tmsh-component).
