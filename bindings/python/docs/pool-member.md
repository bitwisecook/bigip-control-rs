# PoolMember

[Python manual](index.md#api-reference)

A pool member in a configuration snapshot.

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
pool = graph.pool("/Common/backend")

for member in pool.members:
    if member.endpoint is not None:
        print(member.name, member.endpoint.address)
```

## name

```python
name: str
```

Member name from the snapshot.

## endpoint

```python
endpoint: Endpoint | None
```

Parsed endpoint, or `None` if the snapshot does not give a usable address and port.

Types [`Endpoint`](endpoint.md).
