# VirtualServer

[Python manual](../python.md#api-reference)

A virtual server in a configuration snapshot.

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
if vs.destination is not None:
    print(vs.destination.address)
```

## path

```python
path: str
```

Qualified object path.

## destination

```python
destination: Endpoint | None
```

Parsed destination, or `None` when the snapshot has no destination.

Types [`Endpoint`](endpoint.md).

## pool

```python
pool: Pool | None
```

Resolved default pool. Returns `None` when no pool is configured and raises `UnresolvedReferenceError` when the configured pool cannot be resolved.

Types [`Pool`](pool.md).
