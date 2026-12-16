# BIG-IP Python bindings

This PyO3 package gives typed views of SCF, UCS and supported QKView snapshots.
It also runs blue/green and canary rollouts against a fixture.

A graph is an immutable view of one snapshot. It contains:

- Virtual server destinations. An IPv4 or IPv6 host is a Python `ipaddress`
  object. The endpoint holds the route domain and the port.
- Default pools and typed pool members.
- Resolved pool links, with the source object and property of each link.
- The `monitor_policy` of a pool, with its typed mode, the qualified monitor
  paths and the quorum, if it has one. The policy is `None` if the snapshot has
  no monitor expression.

Run these commands from the repository root, in an active virtual environment
with maturin. The first command builds and installs the package. The second
command runs its tests.

```sh
maturin develop --manifest-path bindings/python/Cargo.toml
python -m unittest discover -s bindings/python/tests
```

```python
from pathlib import Path

from bigip_control import Graph

graph = Graph.from_scf(Path("bigip.scf").read_text(), authority="east")
virtual = graph.virtual_server("/Common/checkout")
print(virtual.destination.address)
for link in graph.pool_links(virtual):
    print(link.target, link.parent.path, link.parent_prop)
```

`Graph.from_archive(Path("east.ucs"), format="ucs", authority="east")` resolves
references between the configuration members of an archive. The format is `scf`,
`ucs` or `qkview`. For an encrypted UCS, pass the `passphrase` keyword.

`archive_sha256` is the digest of the original archive bytes. `archive_members`
lists the configuration members in the graph. An SCF is not a container, thus it
has no members.

The graph uses the references that the Rust parser resolves. If the snapshot does
not contain the configured default pool, the graph gives an unresolved link.
The graph contains an indirect link only if the Rust snapshot graph can resolve it.

```python
import json
from pathlib import Path

from bigip_control import FixtureRollout

release = json.loads(Path("fixtures/estate/checkout-two-site-release.json").read_text())
release["rollout"] = {"strategy": "blue_green"}
rollout = FixtureRollout.from_json(json.dumps(release))
outcome = rollout.apply(reject_site="west")
print(outcome.mode, outcome.failure, rollout.weights("east").blue)
```

The fixture starts with all traffic on blue. It uses the Rust estate transaction to
apply and reverse the traffic changes, and it keeps the state in memory.

- For a successful promotion, omit `reject_site`. Then call `rollback()` to
  restore blue.
- To rehearse a release in stages, keep the original canary strategy of the
  example. Each `apply()` advances one stage. A rollback restores the allocation
  from the start of that stage.
- If west rejects the promotion after the canary, east returns to 5% green and
  west stays at 0%.
- To rehearse writes that succeed and a verification that fails, pass
  `fail_verification_site="west"`. The fixture compensates in reverse order.

This package has no function that writes to a device.
