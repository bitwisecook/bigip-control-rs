# Preview and rehearse an LTM and GTM deployment in Python

[Python manual](../python.md) · [Estate deployment guide](../../layers/estate-deployment.md)

![The DNS authority publishes the address of the LTM listener, which serves the backend pool.](../../layers/estate-topology.svg)

[Download the complete Python estate script](../../examples/python_estate.py)
and use the [checkout rehearsal fixture](../../../docs/design/f5/examples/checkout-rehearsal.json)
or your own fixture. Run from the checkout root with the Python package installed.

<!-- example: source wrapper/examples/python_estate.py -->

## Preview with real observations

The script reads the east authority from the SCF file. The DNS authority
has no connected driver, so publication is blocked.

```sh
python3 wrapper/examples/python_estate.py preview docs/design/f5/examples/checkout-rehearsal.json --scf docs/design/f5/examples/checkout.scf
```

Use `plan` with just the JSON file to preview against fixture observations.

## Deploy a fixture

Use `estate.check_deployment(manifest, target)` and
`estate.deploy(manifest, target)`. A target is a `FixtureBackend` or a
mapping from authority names to driver objects. The complete script above
accepts `deploy` and `rollback` modes.

```sh
python3 wrapper/examples/python_estate.py deploy docs/design/f5/examples/checkout-rehearsal.json
```

### Build a topology in Python

Use `Manifest`, `Authority`, `Site` and `DesiredObject` to define the
desired topology in Python. Configuration values accept native `Endpoint`
instances. A bound object handle can supply its `id` to a plan.

<!-- example: source wrapper/examples/python_typed_deploy.py -->

## Rehearse apply and rollback

The script injects a refusal at the Wide IP and checks that compensation
completed with no pending objects.

```sh
python3 wrapper/examples/python_estate.py rollback docs/design/f5/examples/checkout-rehearsal.json
```

## Plan a blue/green or canary release

![The east canary advances to green at both sites or returns to the preceding allocation after a refusal.](../../layers/blue-green.svg)

```sh
python3 wrapper/examples/python_estate.py release docs/design/f5/examples/checkout-two-site-release.json
```

Read the intended allocations and dependency-ordered estate steps in each
stage. [Rehearse release promotion and compensation](stack-examples.md#traffic-allocation-and-application-releases).
