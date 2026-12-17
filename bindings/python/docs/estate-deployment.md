# Preview and rehearse an LTM and GTM deployment in Python

[Python manual](index.md) · [Estate deployment guide](../../../docs/guides/estate-deployment.md)

![The DNS authority publishes the address of the LTM listener, which serves the backend pool.](../../../docs/guides/estate-topology.svg)

[Download the complete Python estate script](../examples/estate/estate.py). Use the
[checkout rehearsal fixture](../../../fixtures/estate/checkout-rehearsal.json)
or your own fixture. Install the Python package, then run the script from the
repository root.

<!-- example: source bindings/python/examples/estate/estate.py -->

## Preview with real observations

The script reads the east authority from the SCF file. The DNS authority has no
connected driver. As a result, the preview blocks the publication step.

```sh
python3 bindings/python/examples/estate/estate.py preview fixtures/estate/checkout-rehearsal.json --scf fixtures/estate/checkout.scf
```

To preview against the observations in the fixture, use `plan` with only the JSON
file.

## Deploy a fixture

`estate.check_deployment(manifest, target)` examines a deployment and changes
nothing. `estate.deploy(manifest, target)` runs it. A target is a `FixtureBackend`
or a mapping from authority names to driver objects. The script above accepts the
`deploy` and `rollback` modes.

No driver supplies a qualified write. Thus `estate.deploy` runs only against a
fixture. With drivers as the target, it raises `DriverError`.

```sh
python3 bindings/python/examples/estate/estate.py deploy fixtures/estate/checkout-rehearsal.json
```

### Build a topology in Python

Define the desired topology with `Manifest`, `Authority`, `ServingPath` and
`DesiredObject`. A configuration value can be a native `Endpoint`. An object
handle can supply its `id` to a plan.

<!-- example: source bindings/python/examples/estate/typed_deploy.py -->

## Rehearse apply and rollback

The fixture refuses the change of the wide IP. The script makes sure that the
compensation is complete and that no object is pending.

```sh
python3 bindings/python/examples/estate/estate.py rollback fixtures/estate/checkout-rehearsal.json
```

## Plan a blue/green or canary release

![The east canary advances to green at both sites or returns to the earlier allocation after a refusal.](../../../docs/guides/blue-green.svg)

```sh
python3 bindings/python/examples/estate/estate.py release fixtures/estate/checkout-two-site-release.json
```

Each stage contains its traffic allocations and its estate steps in dependency
order. [Rehearse release promotion and compensation](stack-examples.md#traffic-allocation-and-application-releases).
