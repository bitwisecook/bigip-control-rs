# Preview and rehearse an LTM and GTM deployment in Go

[Go manual](index.md) · [Estate deployment guide](../../../docs/guides/estate-deployment.md)

![The DNS authority publishes the address of the LTM listener, which serves the backend pool.](../../../docs/guides/estate-topology.svg)

[Complete Go estate program](../examples/estate/main.go) · [Go module](../examples/go.mod)

Run these commands from the repository root with Go and
`bigip-control-bridge` installed. The [checkout rehearsal fixture](../../../fixtures/estate/checkout-rehearsal.json)
defines the writers, sites, objects and dependency edges.

<!-- example: source bindings/go/examples/estate/main.go -->

## Preview with real observations

The preview reads the east authority from the SCF file and blocks DNS
publication because that authority has no connected driver.

```sh
(cd bindings/go/examples && go run ./estate preview ../../../fixtures/estate/checkout-rehearsal.json ../../../fixtures/estate/checkout.scf)
```

For an offline preview from the observations in a fixture, use `plan` with
the same JSON file and omit the SCF argument.

## Deploy a fixture

Use `Client.CheckDeployment` and `Client.Deploy` with a `FixtureBackend`
or `ConnectedEstateInput`. Run the program above in `deploy` mode for a
successful fixture or `rollback` to refuse publication.

```sh
(cd bindings/go/examples && go run ./estate deploy ../../../fixtures/estate/checkout-rehearsal.json)
```

## Rehearse apply and rollback

![Go deployment compensates the DNS objects and then the LTM objects when publication is refused.](../examples/estate.svg)

The program injects a refusal at the Wide IP and checks that compensation
completed with no pending objects.

```sh
(cd bindings/go/examples && go run ./estate rollback ../../../fixtures/estate/checkout-rehearsal.json)
```

## Plan a blue/green or canary release

![The east canary advances to green at both sites or returns to the preceding allocation after a refusal.](../../../docs/guides/blue-green.svg)

```sh
(cd bindings/go/examples && go run ./estate release ../../../fixtures/estate/checkout-two-site-release.json)
```

Read the allocations and ordered estate steps in each stage.
