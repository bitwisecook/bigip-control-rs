# UnresolvedReferenceError

[Python manual](index.md#api-reference)

A subclass of `LookupError`. A property raises it if the snapshot does not contain the configured object.

## Example

```python
from bigip_control import Graph, UnresolvedReferenceError

graph = Graph.from_scf("ltm virtual /Common/checkout { pool /Common/missing }")
vs = graph.virtual_server("/Common/checkout")
try:
    print(vs.pool)
except UnresolvedReferenceError:
    print(graph.pool_link(vs).reference)
```
