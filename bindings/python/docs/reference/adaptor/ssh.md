# Python tmsh driver

[Python adaptor](index.md) · [tmsh command pages](../../../../../reference/python/tmsh/index.html)

```python
TmshDriver(Connection.ssh(authority, account, known_hosts))
TmshDriver(Connection.shell_over_rest(Connection.https(authority, account)))
```

Provide login credentials through `Providers.credentials`. For raw reads and changes,
[use `bigip_control.driver.tmsh`](../../adaptor.md#use-any-tmsh-component).
