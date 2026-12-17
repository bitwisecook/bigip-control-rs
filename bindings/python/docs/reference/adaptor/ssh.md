# Python SSH and TMSH drivers

[Python adaptor](index.md) · [tmsh command pages](../../../../../reference/python/tmsh/index.html)

```python
transport.SSH(host, username, password, known_hosts, port=22)
transport.TMSH(connection)
```

The managed objects need only qualified tmsh list commands. To read or change any other
component, [use `bigip_control.driver.tmsh`](../../adaptor.md#use-any-tmsh-component). `transport.SSH`
runs the commands in an SSH session. `transport.TMSH` takes the options of an SSH or an iControl REST connection.
With `transport.IControlRest` options, it runs the commands through the iControl REST
utility endpoint. The account must have permission to run them.

The SSH driver compares the host key with the key in `known_hosts`. If the file has no
key for the host, the driver records the key and connects. If the keys are different,
the driver refuses the connection.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`.

<!-- example: tmsh Python -->
