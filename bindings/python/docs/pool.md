# Pool

[Python manual](index.md#api-reference)

A pool in a configuration snapshot.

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

Pool members, in the order of the configuration model.

Types [`PoolMember`](pool-member.md).

## monitor_policy

```python
monitor_policy: PoolMonitorPolicy | None
```

Monitor policy, or `None` if the snapshot has no monitor expression. Raises `ValueError` if the expression is not valid.

Types [`PoolMonitorPolicy`](pool-monitor-policy.md).
