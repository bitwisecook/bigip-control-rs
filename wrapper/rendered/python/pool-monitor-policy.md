# PoolMonitorPolicy

[Python manual](../python.md#api-reference)

The normalised monitor expression associated with a pool.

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

policy = pool.monitor_policy
if policy is not None:
    print(policy.mode, policy.minimum, policy.monitor_paths)
```

## mode

```python
mode: PoolMonitorMode
```

How the policy combines or inherits monitor checks.

Types [`PoolMonitorMode`](pool-monitor-mode.md).

## minimum

```python
minimum: int | None
```

Monitor quorum for `AtLeast`, or `None` for the other modes.

## monitor_paths

```python
monitor_paths: list[str]
```

Monitor references associated with the policy.
