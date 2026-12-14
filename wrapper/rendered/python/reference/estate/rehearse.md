# estate.rehearse

[Python estate](index.md) · [Deployment guide](../../estate-deployment.md#rehearse-apply-and-rollback)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../layers/estate-topology.svg)

```python
rehearse(manifest, *, observed=(), reject=None, fail_verification=None,
         rollback_after_apply=False, block_drain=False) -> RehearsalResult
```

Provide fixture `ObservedObject` entries with an object ID and observation.
Inject an object-level refusal or verification failure by passing its
`ObjectId`. `rollback_after_apply` restores the baseline after a
successful apply. `block_drain` leaves protected dependencies pending
after simulated publication withdrawal.

[Complete script and inputs](../../estate-deployment.md)

The result contains the transaction phase, failure, pending IDs, write
receipts and final observations. Rehearsal uses an isolated fixture.
