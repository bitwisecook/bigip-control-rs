# Python management examples

[Python manual](index.md)

## Typed views of a snapshot

[Typed model and archives](../../../docs/guides/model-and-archives.md)

```python
from bigip_control import Adaptor, Connection
from bigip_control.model import ltm

# Open an archive, and read the virtual servers with their pools and iRules.
device = Adaptor.open({"east": Connection.file("east.ucs")}).device("east")
view = device.load(ltm.Virtual, follow=["default_pool", "rules"])

# Show each address and pool. The reason tells why a link has no object.
for path, virtual in view.all(ltm.Virtual).items():
    pool = virtual.links.default_pool
    print(path, virtual.destination, pool.name, pool.reason)
```

A link has a `reason` if the view does not contain its target.

## Traffic allocation and application releases

![Green traffic goes from zero to an east canary to promotion at both sites. On refusal the previous canary allocation is restored.](../../../docs/guides/blue-green.svg)

[Traffic allocation and application releases](../../../docs/guides/application.md)

<!-- example: source bindings/python/examples/orchestrator/rollout.py -->

## Commit and revert a canary on simulated devices

`FixtureDevice` answers iControl REST in memory, so the same code runs without a
BIG-IP. Run `python layers.py --typed`.

<!-- example: source bindings/python/examples/layers.py -->
