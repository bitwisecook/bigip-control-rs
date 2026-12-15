# Python FixtureRollout

[Python applications](index.md) · [Python type reference](../../../python/f5orchestrator/__init__.pyi)

![Promote both sites directly or start with an east canary. Failed promotion restores the preceding allocation.](../../../../../docs/guides/blue-green.svg)

Construct a fixture with `FixtureRollout.from_json(manifest)`, passing the
release as JSON text. `stage_count` and `current_stage` describe progress.

- `apply(reject_site=None, fail_verification_site=None)` advances a stage and
  can inject a site failure. It returns a `RolloutOutcome`.
- `rollback()` compensates the current stage and reports pending objects.
- `weights(site)` returns the site's blue and green basis points.
- `writes` lists attempted fixture changes, with restoration and application flags.

<!-- example: source bindings/python/examples/rollout.py -->

```sh
python3 bindings/python/examples/rollout.py fixtures/estate/checkout-two-site-release.json
```
