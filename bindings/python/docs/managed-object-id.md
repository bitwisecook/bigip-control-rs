# ManagedObjectId

[Python manual](index.md#api-reference)

Identity of an object in a rollout outcome or a write receipt.

## Example

```python
import sys
from pathlib import Path
from bigip_control import FixtureRollout

# Pass checkout-two-site-release.json as the first argument.
rollout = FixtureRollout.from_json(Path(sys.argv[1]).read_text(encoding="utf-8"))
rollout.apply()
for receipt in rollout.writes:
    identity = receipt.object
    print(identity.authority, identity.kind.value, identity.path or identity.name)
    if identity.path is not None:
        print(identity.path.folder, identity.path.partition)
```

## authority

```python
authority: str
```

Configuration authority that owns the object.

## path

```python
path: ObjectPath | None
```

Qualified object path, or `None` if the authority did not supply one. `path.folder`
and `path.partition` give its folder and its partition.

## name

Object name, as the configuration authority records it.

## partition

Partition, as the configuration authority records it.

## kind

Object kind, as an `ObjectKind`.
