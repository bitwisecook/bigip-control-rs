# Python FixtureRollout

[Python applications](index.md) · [Python type reference](../../../python/bigip_control/__init__.pyi)

![Promote both sites directly or start with an east canary. A failed promotion restores the earlier allocation.](../../../../../docs/guides/blue-green.svg)

Build a fixture with `FixtureRollout.from_json(manifest)`. The argument is the release
as JSON text. `stage_count` and `current_stage` show the progress.

- `apply(reject_site=None, fail_verification_site=None)` advances one stage. It can
  simulate a failure at a site. It returns a `RolloutOutcome`.
- `rollback()` compensates the current stage and reports the pending objects.
- `weights(site)` returns the blue and green basis points of the site.
- `writes` lists the attempted changes in the fixture. Each receipt shows if the
  change was a compensation and if the fixture applied it.

<!-- example: source bindings/python/examples/orchestrator/rollout.py -->

```sh
python3 bindings/python/examples/orchestrator/rollout.py fixtures/estate/checkout-two-site-release.json
```
