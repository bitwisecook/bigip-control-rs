# Python SSH and TMSH drivers

[Python adaptor](index.md) · [tmsh command pages](../../../../../reference/python/tmsh/index.html)

```python
drivers.SSH(host, username, password, known_hosts, port=22)
drivers.TMSH(connection)
```

Each driver runs only qualified tmsh list commands. `drivers.SSH` runs them in an SSH
session. `drivers.TMSH` takes the options of an SSH or an iControl REST connection.
With `drivers.IControlRest` options, it runs the commands through the iControl REST
utility endpoint. The account must have permission to run them.

The SSH driver compares the host key with the key in `known_hosts`. If the file has no
key for the host, the driver records the key and connects. If the keys are different,
the driver refuses the connection.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`.

<!-- example: tmsh Python -->
