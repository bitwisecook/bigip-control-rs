# PoolLink

[Python manual](index.md#api-reference)

A configured or inferred reference to a pool, with its source in the graph.

## Example

```python
from bigip_control import Graph

graph = Graph.from_scf("""
ltm pool /Common/backend {
    monitor min 1 of { /Common/tcp /Common/https }
    members { /Common/192.0.2.20:8443 { } }
}
ltm virtual /Common/checkout {
    destination /Common/192.0.2.10:443
    pool /Common/backend
}
""", authority="east")
vs = graph.virtual_server("/Common/checkout")

for link in graph.pool_links(vs):
    print(link.parent.path, link.parent_prop, link.reference)
```

## target

```python
target: Pool | None
```

Resolved pool, or `None` if the snapshot does not contain the pool.

Types [`Pool`](pool.md).

## parent

```python
parent: GraphObject
```

Object that has the source property.

Types [`GraphObject`](graph-object.md).

## parent_prop

```python
parent_prop: str
```

Name of the property that holds the reference.

## reference

```python
reference: str
```

Text of the reference.
