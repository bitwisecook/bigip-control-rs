# Preview and rehearse an LTM and GTM deployment in Go

[Go manual](index.md) · [Estate deployment guide](../../../docs/guides/estate-deployment.md)

![The DNS authority publishes the address of the LTM listener, which serves the backend pool.](../../../docs/guides/estate-topology.svg)

[Complete Go estate program](../examples/estate/estate/main.go) · [Go module](../examples/go.mod)

Install Go and `bigip-control-bridge`, then run these commands from the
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
the transaction in memory. The two functions also accept a `ConnectedEstateInput`.
For connected authorities, the check always has a blocker and `Deploy` returns
an `APIError` with code `bigip.deploy.blocked`. The library does not write to a
device.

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

## Plan a blue/green or canary release

![The east canary advances to green at both sites or returns to the earlier allocation after a refusal.](../../../docs/guides/blue-green.svg)

```sh
(cd bindings/go/examples && go run ./estate/estate release ../../../fixtures/estate/checkout-two-site-release.json)
```

Each stage contains the traffic allocations and the estate steps in dependency
order.
