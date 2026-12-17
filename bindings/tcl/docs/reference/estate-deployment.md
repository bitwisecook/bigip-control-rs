# Preview and rehearse an LTM and GTM deployment in Tcl

[Tcl manual](../index.md) · [Estate deployment guide](../../../../docs/guides/estate-deployment.md)

![Client DNS lookup reaches the wide IP. The selected virtual serves the HTTPS request through its LTM pool.](../../../../docs/guides/estate-topology.svg)

## Define and preview the estate

[Download the complete Tcl estate script](../../examples/estate/estate.tcl).
To describe your application, edit the authority IDs, pool members, listener and
wide IP in the script. Each authority selects a writer and lists its members.
The site connects the LTM listener to its DNS member. The `requires` list of an
object names the objects that it depends on.

[Install the native Tcl package](../index.md). Then run the script from the
repository root. An SCF preview uses the
[checkout snapshot](../../../../fixtures/estate/checkout.scf). In this command,
the DNS authority has no driver, so the preview blocks the publication.

```sh
tclsh9.0 bindings/tcl/examples/estate/estate.tcl scf fixtures/estate/checkout.scf
```

To read live devices, set `EAST_HOST`, `EAST_USERNAME`, `EAST_PASSWORD`,
`DNS_HOST`, `DNS_USERNAME` and `DNS_PASSWORD`. Set `EAST_WRITER` and
`DNS_WRITER` to the device identities that the REST drivers report. To record
the identity of the HA peer in the manifest, set `EAST_PEER`.

```sh
tclsh9.0 bindings/tcl/examples/estate/estate.tcl rest
```

<!-- example: source bindings/tcl/examples/estate/estate.tcl -->

## Deploy a fixture

See the [complete deploy program and connected inputs](estate/deploy.md).

## Rehearse apply and rollback

[Download the Tcl fixture runner](../../examples/estate/plan.tcl). Pass the
[checkout rehearsal](../../../../fixtures/estate/checkout-rehearsal.json)
as data. The result of the supplied fixture is `complete`. This command causes a
wide IP failure. If the compensation is successful, the result is `rolled_back`
with an empty `pending` list.

```sh
fixture=$(mktemp)
trap 'rm -f "$fixture"' EXIT
jq '.reject = .manifest.publication' fixtures/estate/checkout-rehearsal.json > "$fixture"
tclsh9.0 bindings/tcl/examples/estate/plan.tcl estate_rehearse "$fixture"
```

<!-- example: source bindings/tcl/examples/estate/plan.tcl -->

## Plan a blue/green or canary release

![An east canary keeps 5% green if west rejects promotion. A successful promotion sets both sites to 100% green.](../../../../docs/guides/blue-green.svg)

```sh
tclsh9.0 bindings/tcl/examples/estate/plan.tcl application_plan fixtures/estate/checkout-two-site-release.json
```

The runner reads a [release JSON file](../../../../fixtures/estate/checkout-two-site-release.json).
In the result, `stages` gives the traffic weights and the estate steps of each
stage.
