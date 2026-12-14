# ::bigip::preview_estate_with_drivers

[Tcl estate](index.md) · [Driver reference](../adaptor/index.md)

```tcl
::bigip::preview_estate_with_drivers input ?executable?
```

Pass a manifest and a `drivers` dictionary keyed by manifest authority.
The result dictionary contains `steps` and `diagnostics`. A failed read
preserves the error and blocks dependent steps.

```tcl
set preview [::bigip::preview_estate_with_drivers \
    [dict create manifest $manifest drivers [dict create east $east dns $dns]]]
puts [dict get $preview diagnostics]
```
