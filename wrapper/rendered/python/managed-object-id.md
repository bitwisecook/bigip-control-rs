# ManagedObjectId

[Python manual](../python.md#api-reference)

Identity exposed for a rollout object or receipt.

## Example

```python
import sys
from pathlib import Path
from f5orchestrator import FixtureRollout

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

Qualified object path when supplied by the authority. Use `path.folder`
and `path.partition` to navigate its administrative hierarchy.

## name

The object's name as stored by its configuration authority.

## partition

The recorded partition of the identity.

## kind

The native `ObjectKind` describing the object.
