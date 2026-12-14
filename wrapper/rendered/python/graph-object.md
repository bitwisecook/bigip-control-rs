# GraphObject

[Python manual](../python.md#api-reference)

Read-only identity of a configuration graph object.

## Example

```python
from f5orchestrator import Graph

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

source = graph.pool_link(vs)
if source is not None:
    print(source.parent.authority, source.parent.kind, source.parent.path)
```

## authority

```python
authority: str
```

Configuration authority supplied when opening the snapshot.

## kind

```python
kind: str
```

Configuration model kind, for example `ltm_virtual`.

## path

```python
path: str
```

Qualified object path.
