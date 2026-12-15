# Preview and rehearse an LTM and GTM deployment in Tcl

[Tcl manual](../index.md) · [Estate deployment guide](../../../../docs/guides/estate-deployment.md)

![Client DNS lookup reaches the Wide IP. The selected virtual serves the HTTPS request through its LTM pool.](../../../../docs/guides/estate-topology.svg)

## Define and preview the estate

[Download the complete Tcl estate script](../../examples/estate.tcl).
Edit the authority IDs, pool members, listener and Wide IP in the script
to describe your application. Each authority selects a writer and lists its
members. The site ties the LTM listener to its DNS member. The object's
`requires` list names the prerequisites for that object.

Run from the checkout root with the [native Tcl package installed](../index.md).
An SCF preview uses the [checkout snapshot](../../../../fixtures/estate/checkout.scf).
The DNS authority has no driver in this invocation, so publication is blocked.

```sh
tclsh9.0 bindings/tcl/examples/estate.tcl scf fixtures/estate/checkout.scf
```

For live readback, set `EAST_HOST`, `EAST_USERNAME`, `EAST_PASSWORD`,
`DNS_HOST`, `DNS_USERNAME` and `DNS_PASSWORD`. Set `EAST_WRITER` and
`DNS_WRITER` to the verified device identities reported by the REST drivers.
Optionally set `EAST_PEER` to record the HA peer's identity in the manifest.

```sh
tclsh9.0 bindings/tcl/examples/estate.tcl rest
```

<!-- example: source bindings/tcl/examples/estate.tcl -->

## Deploy a fixture

See the [complete deploy program and connected inputs](estate/deploy.md).

## Rehearse apply and rollback

[Download the Tcl fixture runner](../../examples/plan.tcl). Pass the
[checkout rehearsal](../../../../fixtures/estate/checkout-rehearsal.json)
as data. The supplied fixture reports `complete`. This command injects a
Wide IP failure. Successful compensation reports `rolled_back` with an
empty `pending` list.

```sh
fixture=$(mktemp)
trap 'rm -f "$fixture"' EXIT
jq '.reject = .manifest.publication' fixtures/estate/checkout-rehearsal.json > "$fixture"
tclsh9.0 bindings/tcl/examples/plan.tcl estate_rehearse "$fixture"
```

<!-- example: source bindings/tcl/examples/plan.tcl -->

## Plan a blue/green or canary release

![An east canary retains 5% green if west rejects promotion. A successful promotion sets both sites to 100% green.](../../../../docs/guides/blue-green.svg)

```sh
tclsh9.0 bindings/tcl/examples/plan.tcl application_plan fixtures/estate/checkout-two-site-release.json
```

The runner accepts a [release JSON file](../../../../fixtures/estate/checkout-two-site-release.json).
Read `stages` for the intended traffic weights and estate steps at each stage.
