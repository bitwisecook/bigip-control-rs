# Preview and rehearse an LTM and GTM deployment in Tcl

[Tcl manual](../tcl.md) · [Estate deployment guide](../../layers/estate-deployment.md)

![Client DNS lookup reaches the Wide IP. The selected virtual serves the HTTPS request through its LTM pool.](../../layers/estate-topology.svg)

## Define and preview the estate

[Download the complete Tcl estate script](../../examples/tcl_estate.tcl).
Edit the authority IDs, pool members, listener and Wide IP in the script
to describe your application. Each authority selects a writer and lists its
members. The site ties the LTM listener to its DNS member. The object's
`requires` list names the prerequisites for that object.

Run from the checkout root with the [native Tcl package installed](../tcl.md).
An SCF preview uses the [checkout snapshot](../../../docs/design/f5/examples/checkout.scf).
The DNS authority has no driver in this invocation, so publication is blocked.

```sh
tclsh9.0 wrapper/examples/tcl_estate.tcl scf docs/design/f5/examples/checkout.scf
```

For live readback, set `EAST_HOST`, `EAST_USERNAME`, `EAST_PASSWORD`,
`DNS_HOST`, `DNS_USERNAME` and `DNS_PASSWORD`. Set `EAST_WRITER` and
`DNS_WRITER` to the verified device identities reported by the REST drivers.
Optionally set `EAST_PEER` to record the HA peer's identity in the manifest.

```sh
tclsh9.0 wrapper/examples/tcl_estate.tcl rest
```

<!-- example: source wrapper/examples/tcl_estate.tcl -->

## Deploy a fixture

See the [complete deploy program and connected inputs](estate/deploy.md).

## Rehearse apply and rollback

[Download the Tcl fixture runner](../../examples/tcl_plan.tcl). Pass the
[checkout rehearsal](../../../docs/design/f5/examples/checkout-rehearsal.json)
as data. The supplied fixture reports `complete`. This command injects a
Wide IP failure. Successful compensation reports `rolled_back` with an
empty `pending` list.

```sh
fixture=$(mktemp)
trap 'rm -f "$fixture"' EXIT
jq '.reject = .manifest.publication' docs/design/f5/examples/checkout-rehearsal.json > "$fixture"
tclsh9.0 wrapper/examples/tcl_plan.tcl estate_rehearse "$fixture"
```

<!-- example: source wrapper/examples/tcl_plan.tcl -->

## Plan a blue/green or canary release

![An east canary retains 5% green if west rejects promotion. A successful promotion sets both sites to 100% green.](../../layers/blue-green.svg)

```sh
tclsh9.0 wrapper/examples/tcl_plan.tcl application_plan docs/design/f5/examples/checkout-two-site-release.json
```

The runner accepts a [release JSON file](../../../docs/design/f5/examples/checkout-two-site-release.json).
Read `stages` for the intended traffic weights and estate steps at each stage.
