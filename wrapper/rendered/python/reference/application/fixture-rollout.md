# Python FixtureRollout

[Python applications](index.md) · [Python type reference](../../../../python/python/f5orchestrator/__init__.pyi)

![Promote both sites directly or start with an east canary. Failed promotion restores the preceding allocation.](../../../../layers/blue-green.svg)

Construct a fixture with `FixtureRollout.from_json(manifest)`, passing the
release as JSON text. `stage_count` and `current_stage` describe progress.

- `apply(reject_site=None, fail_verification_site=None)` advances a stage and
  can inject a site failure. It returns a `RolloutOutcome`.
- `rollback()` compensates the current stage and reports pending objects.
- `weights(site)` returns the site's blue and green basis points.
- `writes` lists attempted fixture changes, with restoration and application flags.

<!-- example: source wrapper/examples/python_rollout.py -->

```sh
python3 wrapper/examples/python_rollout.py docs/design/f5/examples/checkout-two-site-release.json
```
