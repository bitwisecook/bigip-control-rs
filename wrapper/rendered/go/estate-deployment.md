# Preview and rehearse an LTM and GTM deployment in Go

[Go manual](../go.md) · [Estate deployment guide](../../layers/estate-deployment.md)

![The DNS authority publishes the address of the LTM listener, which serves the backend pool.](../../layers/estate-topology.svg)

[Complete Go estate program](../../examples/go/estate/main.go) · [Go module](../../examples/go/go.mod)

Run these commands from the repository root with Go and
`bigip-control-bridge` installed. The [checkout rehearsal fixture](../../../docs/design/f5/examples/checkout-rehearsal.json)
defines the writers, sites, objects and dependency edges.

<!-- example: source wrapper/examples/go/estate/main.go -->

## Preview with real observations

The preview reads the east authority from the SCF file and blocks DNS
publication because that authority has no connected driver.

```sh
(cd wrapper/examples/go && go run ./estate preview ../../../docs/design/f5/examples/checkout-rehearsal.json ../../../docs/design/f5/examples/checkout.scf)
```

For an offline preview from the observations in a fixture, use `plan` with
the same JSON file and omit the SCF argument.

## Deploy a fixture

Use `Client.CheckDeployment` and `Client.Deploy` with a `FixtureBackend`
or `ConnectedEstateInput`. Run the program above in `deploy` mode for a
successful fixture or `rollback` to refuse publication.

```sh
(cd wrapper/examples/go && go run ./estate deploy ../../../docs/design/f5/examples/checkout-rehearsal.json)
```

## Rehearse apply and rollback

![Go deployment compensates the DNS objects and then the LTM objects when publication is refused.](../../examples/go-estate.svg)

The program injects a refusal at the Wide IP and checks that compensation
completed with no pending objects.

```sh
(cd wrapper/examples/go && go run ./estate rollback ../../../docs/design/f5/examples/checkout-rehearsal.json)
```

## Plan a blue/green or canary release

![The east canary advances to green at both sites or returns to the preceding allocation after a refusal.](../../layers/blue-green.svg)

```sh
(cd wrapper/examples/go && go run ./estate release ../../../docs/design/f5/examples/checkout-two-site-release.json)
```

Read the allocations and ordered estate steps in each stage.
