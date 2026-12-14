# ::bigip::rehearse_estate

[Tcl estate](index.md) · [Deployment guide](../../../layers/estate-deployment.md)

```tcl
::bigip::rehearse_estate fixture ?executable?
```

Supply a `manifest` and the fixture's `observed` baselines. Optional
`reject` and `fail_verification` identify objects where the fixture should
fail. Set `rollback_after_apply` to restore the baseline after apply.
Set `block_drain` to leave dependencies protected at the simulated drain barrier.

The response contains the transaction `mode`, optional `failure`,
`pending` objects, a `writes` trace, and the final `observed` states.
Rehearsal uses an isolated fixture.
