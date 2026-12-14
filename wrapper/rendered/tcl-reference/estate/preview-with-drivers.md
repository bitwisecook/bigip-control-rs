# Estate preview_with_drivers

[Tcl estate](index.md) · [Driver reference](../adaptor/index.md)

```tcl
$estate preview_with_drivers manifest drivers
```

Pass a manifest and a `drivers` dictionary keyed by manifest authority.
The result dictionary contains `steps` and `diagnostics`. A failed read
preserves the error and blocks dependent steps.

```tcl
set estate [::bigip::Estate new]
set preview [$estate preview_with_drivers $manifest [dict create east $east dns $dns]]
puts [dict get $preview diagnostics]
```
