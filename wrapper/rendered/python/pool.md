# Pool

[Python manual](../python.md#api-reference)

A pool resolved in a configuration snapshot.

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
    print(member.name, member.endpoint)
```

## path

```python
path: str
```

Qualified object path.

## members

```python
members: list[PoolMember]
```

Pool member views in the order returned by the configuration model.

Types [`PoolMember`](pool-member.md).

## monitor_policy

```python
monitor_policy: PoolMonitorPolicy | None
```

Managed monitor policy, or `None` when the snapshot omits the expression. Raises `ValueError` if the expression cannot be parsed.

Types [`PoolMonitorPolicy`](pool-monitor-policy.md).
