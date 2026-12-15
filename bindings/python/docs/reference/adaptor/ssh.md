# Python SSH and TMSH drivers

[Python adaptor](index.md) · [tmsh command pages](../../../../../reference/python/tmsh/index.html)

```python
drivers.SSH(host, username, password, known_hosts, port=22)
drivers.TMSH(connection)
```

Use SSH for qualified live tmsh list commands. The driver verifies stored host
keys and records first-seen keys in `known_hosts`. The REST utility carrier
requires a POST, which the native transport currently blocks.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`.

<!-- example: tmsh Python -->
