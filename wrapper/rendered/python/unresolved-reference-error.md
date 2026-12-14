# UnresolvedReferenceError

[Python manual](../python.md#api-reference)

A `LookupError` raised when a configured reference cannot be resolved.

## Example

```python
from f5orchestrator import Graph, UnresolvedReferenceError

graph = Graph.from_scf("ltm virtual /Common/checkout { pool /Common/missing }")
vs = graph.virtual_server("/Common/checkout")
try:
    print(vs.pool)
except UnresolvedReferenceError:
    print(graph.pool_link(vs).reference)
```
