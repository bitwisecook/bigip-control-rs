# Adaptor observe

[Tcl adaptor](index.md)

```tcl
$adaptor observe id fields ?writer?
```

Construct the adaptor with a driver. Optionally pass
`writer` to require a specific connected writer. `fields` is a list of
managed property names. The result dictionary contains `writer` and
`observation`. Inspect the observation's `state` before using its `value`.

Save the script and pass an SCF snapshot containing /Common/checkout as its first argument.

```tcl
package require bigip::binding 2.0
set source [::bigip::SCF new [lindex $argv 0]]
set adaptor [::bigip::Adaptor new $source]
set vip [dict create authority east partition Common kind virtual name /Common/checkout]
try {
    puts [$adaptor observe $vip {destination pool}]
} finally {
    $adaptor destroy
    $source destroy
}
```

A driver failure raises an error with a `BIGIP` error code. Unsupported or
incomplete projections remain unknown.
