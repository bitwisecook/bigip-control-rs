# estate.rehearse

[Python estate](index.md) · [Deployment guide](../../estate-deployment.md#rehearse-apply-and-rollback)
[`rehearse`](../../../../../python-api/api/bigip_control.estate.rehearse.html#bigip_control.estate.rehearse) · [`RehearsalResult`](../../../../../python-api/api/bigip_control.estate.RehearsalResult.html#bigip_control.estate.RehearsalResult) · [`FixtureBackend`](../../../../../python-api/api/bigip_control.estate.FixtureBackend.html#bigip_control.estate.FixtureBackend) · [Estate definition](../../../../../docs/design/estate-definition.md)

## Test the estate procedure in memory

A [rehearsal](../../../../../docs/glossary.rst#term-Rehearsal) starts from supplied observations and uses a [fixture](../../../../../docs/glossary.rst#term-Fixture) backend to apply the procedure. It can show successful changes, failed verification, and [rollback](../../../../../docs/glossary.rst#term-Rollback) while preserving the original fixture data.

<a id="rehearse-diagram"></a>

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```python
rehearse(manifest, *, observed=(), reject=None, fail_verification=None,
         rollback_after_apply=False, block_drain=False) -> RehearsalResult
```

`observed` is the initial state of the fixture. Each `ObservedObject` has an object ID
and an observation.

- `reject` is the `ObjectId` of a change that the fixture refuses.
- `fail_verification` is the `ObjectId` of a change that fails its verification.
- `rollback_after_apply` restores the initial state after a successful apply.
- `block_drain` simulates traffic that does not drain after the rollback of the
  publication. The protected dependencies stay pending.

## Exercise rollback after a simulated apply

<!-- example: source bindings/python/examples/estate/estate.py -->

```sh
python3 bindings/python/examples/estate/estate.py rollback fixtures/estate/checkout-rehearsal.json
```

The result contains the transaction phase, the failure, the pending IDs, the write
receipts and the final observations. A rehearsal opens no connection.
