# Preview and rehearse an LTM and GTM deployment in Go

[Go manual](index.md) · [Estate deployment guide](../../../docs/guides/estate-deployment.md)

![The DNS authority publishes the address of the LTM listener, which serves the backend pool.](../../../docs/guides/estate-topology.svg)

[Complete Go estate program](../examples/estate/estate/main.go) · [Go module](../examples/go.mod)

Install the native Go SDK, then run these commands from the
repository root. The [checkout rehearsal
fixture](../../../fixtures/estate/checkout-rehearsal.json) contains the writers,
sites, objects and dependencies.

<!-- example: source bindings/go/examples/estate/estate/main.go -->

## Preview with real observations

The preview reads the east authority from the SCF file. The DNS authority has no
driver, thus the preview blocks the DNS publication.

```sh
(cd bindings/go/examples && go run ./estate/estate preview ../../../fixtures/estate/checkout-rehearsal.json ../../../fixtures/estate/checkout.scf)
```

To use the observations in the fixture, use `plan` with the same JSON file and
no SCF argument.

## Deploy a fixture

Give `estate.CheckDeployment` and `estate.Deploy` a `FixtureBackend`, which runs
the transaction in memory. They do not write to a device. To change devices, use
[a coordinated change](reference/adaptor/native.md) of the package
`adaptor/native`.

Run the program above in `deploy` mode for a deployment that succeeds:

```sh
(cd bindings/go/examples && go run ./estate/estate deploy ../../../fixtures/estate/checkout-rehearsal.json)
```

## Rehearse apply and rollback

![Go deployment compensates the DNS objects and then the LTM objects when publication is refused.](../examples/estate.svg)

In `rollback` mode, the fixture refuses the change to the wide IP. The program
makes sure that the rollback is complete and that no object is pending.

```sh
(cd bindings/go/examples && go run ./estate/estate rollback ../../../fixtures/estate/checkout-rehearsal.json)
```

## Bind DNS serving paths to an estate

Use `Adaptor.EstateWithServingPaths` to bind a Wide IP to its two serving
cohorts. Set the DNS authority, DNS pool for each cohort, and the authority and
virtual server for each listener. The SDK copies these paths when it opens
the estate. Opening the estate sends no device request.

Keep the ID from an admitted workload stage. Reopen the same journal before
calling `Estate.StageStatus` after a lost reply. `Estate.Recover` continues
unfinished stages in that journal. Use the original workload stage's
`Recover` method to recover only that stage and recheck its workload intent.

[Estate transaction design](../../../docs/design/layers.md#estate-transactions)
· [Go estate fixture](../adaptor/native/workload_stage_test.go)

## Plan a blue/green or canary release

![The east canary advances to green at both sites or returns to the earlier allocation after a refusal.](../../../docs/guides/blue-green.svg)

```sh
(cd bindings/go/examples && go run ./estate/estate release ../../../fixtures/estate/checkout-two-site-release.json)
```

Each stage contains the traffic allocations and the estate steps in dependency
order.
