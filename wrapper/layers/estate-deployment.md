# Preview and rehearse an LTM and GTM deployment

[Estate orchestration](estate.md) · [API coverage](../rendered/coverage.md)

The [checkout manifest and fixture baselines](../../docs/design/f5/examples/checkout-rehearsal.json)
describe an LTM TCP monitor, pool and virtual, then a GTM server virtual,
A pool and A Wide IP. The coordinator applies dependencies before activation
and verifies the serving path before publishing the Wide IP.

## Preview with real observations

Bind each authority in the manifest to its own read driver. REST uses the
appliance identity established at connection time and checks it against the
manifest writer, for example `machineId:<id>` or `baseMac:<address>`. SSH uses
the explicitly configured host as the writer. Archive reads
carry no live writer identity. Missing or incomplete observations block the
affected steps and their dependants.

The drivers accept `rest` (HTTPS), `ssh` (tmsh via SSH), and `archive` (SCF,
UCS or QKView). Read commands on the live REST utility carrier remain gated
by the transport's POST protection. Use SSH when tmsh is needed.
[Driver coverage](../rendered/coverage.md)

### Python

```python
import json
from pathlib import Path
from f5orchestrator import drivers, estate

examples = Path("docs/design/f5/examples")
fixture = json.loads((examples / "checkout-rehearsal.json").read_text())
result = estate.preview_with_drivers(
    fixture["manifest"],
    connections={"east": drivers.SCF(examples / "checkout.scf")},
)
print(result["steps"])
print(result["diagnostics"])
```

### Go

```go
var input bigip.RehearsalInput
if err := json.Unmarshal(fixtureJSON, &input); err != nil {
    return err
}
client := bigip.Client{}
preview, err := client.PreviewEstateWithDrivers(ctx, bigip.ConnectedEstateInput{
    Manifest: input.Manifest,
    Drivers: map[string]bigip.ReadDriver{
        "east": {Kind: bigip.ArchiveDriver, Format: "scf", Path: "docs/design/f5/examples/checkout.scf"},
    },
})
if err != nil {
    return err
}
fmt.Println(preview.Steps, preview.Diagnostics)
```

### Tcl

```tcl
package require bigip::binding
set east [dict create kind archive format scf path docs/design/f5/examples/checkout.scf]
set vip [dict create authority east partition Common kind virtual name /Common/checkout]
set observation [::bigip::observe [dict create driver $east id $vip fields {destination pool}]]
puts [dict get $observation observation]

# With the Tcl manifest dict from the estate planner:
# set preview [::bigip::preview_estate_with_drivers [dict create manifest $manifest drivers [dict create east $east]]]
```

The example binds only the east authority. The unbound DNS authority makes
publication blocked in every language.

## Rehearse apply and rollback

Rehearsal opens no management connections. It uses explicit fixture baselines,
the same Rust virtual transaction in every binding, and an in-memory
checkpoint. Use the fixture observations only for rehearsal.

| Input | Effect |
| --- | --- |
| `reject` | Refuse the forward write for this object. Setting it to the Wide IP exercises compensation of the earlier LTM and GTM changes. |
| `fail_verification` | Fail readback or readiness verification for this object. |
| `rollback_after_apply` | After a successful apply, restore the baseline. |
| `block_drain` | Hold the simulated drain barrier after publication is restored. The result remains in `rollback` and lists protected dependencies as pending. |

```python
from f5orchestrator import estate
from f5orchestrator.adaptor import ObjectId, Observation, ObservationState

manifest = fixture["manifest"]
baselines = [
    estate.ObservedObject(
        ObjectId(**item["id"]),
        Observation(ObservationState.VERSIONED_ABSENT, item["observation"]["revision"]),
    )
    for item in fixture["observed"]
]
result = estate.rehearse(manifest, observed=baselines, reject=ObjectId(**manifest["publication"]))
assert result.mode == "rolled_back"
assert not result.pending
```

In Go, set `input.Reject = &input.Manifest.Publication` and call
`client.RehearseEstate(ctx, input)`. In Tcl, an already encoded manifest can
be submitted directly through the protocol so its nested JSON values retain
their types.

```tcl
package require bigip::binding
package require json
package require json::write
set file [open docs/design/f5/examples/checkout-rehearsal.json r]
try {
    set fixture [read $file]
} finally {
    close $file
}
set request [::json::write object version 1 operation [::json::write string estate_rehearse] input $fixture]
set response [::json::json2dict [::bigip::invoke $request]]
puts [dict get $response result mode]
```

Use `::bigip::rehearse_estate` for Tcl dictionaries. As with the existing
estate preview, object-specific `desired` and observation `value` fields
are JSON fragments.

## Evidence required for live estate apply

| Scope | Capture needed on the target build and role |
| --- | --- |
| LTM TCP monitor | Readback of defaults, interval and timeout. Create, update and inverse after a partial failure. |
| LTM pool and virtual | Complete member reads, monitor-policy and pool attachment readback, create and delete, ownership, conditional updates and verified rollback while traffic is present. |
| GTM server virtual, A pool and A Wide IP | Server and child virtual identity, member references, pool ordering, complete readback, create and inverse operations, and readiness before DNS publication. |
| HA and GTM sync | Verify the designated writer before submission. Capture writer change, peer convergence, restored publication and traffic drain. Device-group sync and GTM sync need independent checks. |
| Cross-authority recovery | Qualify the local fence and inverse on each authority, then capture commit acknowledgement loss and a rejected Wide IP after LTM apply. Prove what remains pending when compensation or drain is incomplete. |

Live writes remain disabled. The fixture tests cover ordering, rollback and
drain barriers. Appliance qualification requires the captures above.
