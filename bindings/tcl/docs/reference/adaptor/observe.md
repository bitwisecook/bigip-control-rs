# Adaptor observe

[Tcl adaptor](index.md)

```tcl
$adaptor observe id fields ?writer?
```

Construct the adaptor with a driver. Pass an ObjectId or a managed object
handle and a list of managed property names. The Projection exposes
`writer` and `observation`. Inspect the observation's `state` before using
its `value`. The optional writer argument requires a particular connected
writer.

Save the script and pass an SCF snapshot containing /Common/checkout as its first argument.

```tcl
package require bigip::binding 2.0
set source [::bigip::SCF new [lindex $argv 0]]
set adaptor [::bigip::Adaptor new $source]
try {
    set virtual [$adaptor virtual_server /Common/checkout]
    set projection [$virtual observe {destination pool}]
    puts [[$projection observation] state]
    puts [[$virtual destination] text]
} finally {
    $adaptor destroy
    $source destroy
}
```

A driver failure raises an error with a `BIGIP` error code. Unsupported or
incomplete projections remain unknown.
