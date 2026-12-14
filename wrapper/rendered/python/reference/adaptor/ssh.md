# Python SSH and TMSH drivers

[Python adaptor](index.md) · [tmsh command pages](../../../python-reference/tmsh/index.html)

```python
drivers.SSH(host, username, password, known_hosts, port=22)
drivers.TMSH(connection)
```

Use SSH for qualified live tmsh list commands. The driver verifies stored host
keys and records first-seen keys in `known_hosts`. The REST utility carrier
requires a POST, which the native transport currently blocks.

```python
from pathlib import Path
from f5orchestrator import adaptor, drivers

known_hosts = Path.home() / ".ssh" / "known_hosts"
carrier = drivers.SSH("ltm.example.net", "reader", password, known_hosts)
client = adaptor.Adaptor(driver=drivers.TMSH(carrier))
```
