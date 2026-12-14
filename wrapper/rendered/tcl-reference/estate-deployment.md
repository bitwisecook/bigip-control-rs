# Preview and rehearse an LTM and GTM deployment in Tcl

[Tcl manual](../tcl.md) · [Estate deployment guide](../../layers/estate-deployment.md)

## Preview with real observations

```tcl
package require bigip::binding
set east [::bigip::SCF new docs/design/f5/examples/checkout.scf]
set adaptor [::bigip::Adaptor new $east]
set estate [::bigip::Estate new]
try {
    set vip {authority east partition Common kind virtual name /Common/checkout}
    set observation [$adaptor observe $vip {destination pool}]
    puts [dict get $observation observation]

    # Given an estate manifest dictionary:
    # set preview [$estate preview_with_drivers $manifest [dict create east $east]]
} finally {
    $estate destroy
    $adaptor destroy
    $east destroy
}
```

Only the east authority is connected in this example. The plan blocks DNS publication.

## Rehearse apply and rollback

The bridge can rehearse a JSON fixture from disk while preserving its nested
property types. The supplied example reports `complete`.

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
set bridge [::bigip::Bridge new]
try {
    set response [::json::json2dict [$bridge invoke $request]]
    puts [dict get $response result mode]
} finally {
    $bridge destroy
}
```

With a Tcl fixture dictionary, set `reject` to the publication object to test
compensation. Use [`::bigip::value`](values.md#kind-specific-properties) for kind-specific
`desired` and observation `value` fields.

```tcl
dict set fixture reject [dict get $fixture manifest publication]
set result [$estate rehearse $fixture]
puts [dict get $result mode]
```

A successful compensation reports `rolled_back` with an empty `pending` list.
