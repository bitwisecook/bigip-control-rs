# ::bigip::observe

[Tcl adaptor](index.md)

```tcl
::bigip::observe input ?executable?
```

The input dictionary contains `driver`, `id`, and `fields`. Optionally set
`writer` to require a specific connected writer. `fields` is a list of
managed property names. The result dictionary contains `writer` and
`observation`. Inspect the observation's `state` before using its `value`.

```tcl
set source [dict create kind archive format scf path checkout.scf]
set vip [dict create authority east partition Common kind virtual name /Common/checkout]
set result [::bigip::observe [dict create driver $source id $vip fields {destination pool}]]
puts [dict get $result observation]
```

A driver failure raises an error with a `BIGIP` error code. Unsupported or
incomplete projections remain unknown.
