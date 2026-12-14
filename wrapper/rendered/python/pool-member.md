# PoolMember

[Python manual](../python.md#api-reference)

A pool member as captured in a snapshot.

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
pool = graph.pool("/Common/backend")

for member in pool.members:
    if member.endpoint is not None:
        print(member.name, member.endpoint.address)
```

## name

```python
name: str
```

Member name as captured by the model.

## endpoint

```python
endpoint: Endpoint | None
```

Parsed endpoint if the captured member contains a usable address and endpoint spelling.

Types [`Endpoint`](endpoint.md).
