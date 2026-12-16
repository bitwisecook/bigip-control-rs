# VirtualServer

[Python manual](index.md#api-reference)

A virtual server in a configuration snapshot.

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

Parsed destination, or `None` if the snapshot has no destination.

Types [`Endpoint`](endpoint.md).

## pool

```python
pool: Pool | None
```

Resolved default pool, or `None` if there is no configured pool. Raises `UnresolvedReferenceError` if the snapshot does not contain the configured pool.

Types [`Pool`](pool.md).
