# Adaptor observe

[Tcl adaptor](index.md)

```tcl
$adaptor observe id fields ?writer?
```

Create the adaptor with a driver. Pass an ObjectId or a managed object handle,
and a list of managed property names. The Projection has `writer` and
`observation`. Read the `state` of the observation before you use its `value`.
If you pass a writer, the connected writer must be the same.

Save the script. Then pass an SCF snapshot that contains /Common/checkout as its
first argument.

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

If the driver fails, the method causes an error with a `BIGIP` error code. A
projection that is incomplete or not supported has the state unknown.
