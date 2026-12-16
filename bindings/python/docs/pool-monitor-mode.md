# PoolMonitorMode

[Python manual](index.md#api-reference)

How a pool selects its monitors.

## Example

```python
from bigip_control import Graph, PoolMonitorMode

graph = Graph.from_scf("ltm pool /Common/backend { monitor min 1 of { /Common/tcp /Common/https } }")
pool = graph.pool("/Common/backend")
policy = pool.monitor_policy
if policy is not None and policy.mode == PoolMonitorMode.AtLeast:
    print(policy.minimum)
```

## Inherit

```python
Inherit: ClassVar[PoolMonitorMode]
```

The setting is `default`. A pool member with this setting uses the monitors of
its pool.

## Disabled

```python
Disabled: ClassVar[PoolMonitorMode]
```

The pool explicitly disables its monitors.

## AllOf

```python
AllOf: ClassVar[PoolMonitorMode]
```

All the listed monitors must succeed.

## AtLeast

```python
AtLeast: ClassVar[PoolMonitorMode]
```

The configured minimum number of the listed monitors must succeed.
