# Python management examples

[Python manual](../python.md)

## Typed model, graph and archives

[Typed model, graph and archives](../../layers/model-and-archives.md)

```python
from f5orchestrator import Graph

graph = Graph.from_scf("""
ltm pool /Common/App/backend {
    members { /Common/App/192.0.2.20:8443 { } }
}
ltm virtual /Common/App/checkout {
    destination /Common/App/[2001:db8::10%0]:any
    pool /Common/App/backend
}
""", authority="east")
virtual = graph.virtual_server("/Common/App/checkout")
assert virtual.destination.route_domain == 0
for link in graph.pool_links(virtual):
    print(link.parent.path, link.parent_prop, link.reference, link.target.path)
```

## Traffic allocation and application releases

![Green traffic goes from zero to an east canary to promotion at both sites. On refusal the previous canary allocation is restored.](../../layers/blue-green.svg)

[Traffic allocation and application releases](../../layers/application.md)

```python
import sys
from pathlib import Path
from f5orchestrator import FixtureRollout

# Pass checkout-two-site-release.json as the first argument.
manifest = Path(sys.argv[1]).read_text(encoding="utf-8")
release = FixtureRollout.from_json(manifest)
release.apply()
assert release.weights("east").green == 500
assert release.weights("west").green == 0

failed = release.apply(reject_site="west")
assert failed.failure is not None
assert release.weights("east").green == 500
assert release.weights("west").green == 0
assert not failed.pending
print(failed.failure)

release = FixtureRollout.from_json(manifest)
release.apply()
release.apply()
assert all(release.weights(site).green == 10_000 for site in ("east", "west"))
print("Both sites promoted to green")
```
