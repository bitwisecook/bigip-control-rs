# Python FixtureRollout

[Python applications](index.md) · [Python type reference](../../../../python/python/f5orchestrator/__init__.pyi)

Construct a fixture with `FixtureRollout.from_json(manifest)`, passing the
release as JSON text. `stage_count` and `current_stage` describe progress.

- `apply(reject_site=None, fail_verification_site=None)` advances a stage and
  can inject a site failure. It returns a `RolloutOutcome`.
- `rollback()` compensates the current stage and reports pending objects.
- `weights(site)` returns the site's blue and green basis points.
- `writes` lists attempted fixture changes, with restoration and application flags.

```python
from f5orchestrator import FixtureRollout

rollout = FixtureRollout.from_json(release_json)
outcome = rollout.apply()
print(outcome.mode, rollout.weights("east").green)
```
