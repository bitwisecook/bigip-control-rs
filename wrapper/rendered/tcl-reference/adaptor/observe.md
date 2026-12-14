# Adaptor observe

[Tcl adaptor](index.md)

```tcl
$adaptor observe id fields ?writer?
```

Construct the adaptor with a driver. Optionally pass
`writer` to require a specific connected writer. `fields` is a list of
managed property names. The result dictionary contains `writer` and
`observation`. Inspect the observation's `state` before using its `value`.

```tcl
set source [::bigip::SCF new checkout.scf]
set adaptor [::bigip::Adaptor new $source]
set vip [dict create authority east partition Common kind virtual name /Common/checkout]
set result [$adaptor observe $vip {destination pool}]
puts [dict get $result observation]
```

A driver failure raises an error with a `BIGIP` error code. Unsupported or
incomplete projections remain unknown.
