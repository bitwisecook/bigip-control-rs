# Tcl archive drivers

[Tcl adaptor](index.md)

Use `SCF new path`, `UCS new path` or `QKView new path`. Pass an options
dictionary with `passphrase` for an encrypted UCS when needed.
Use `::bigip::Archive new format path ?options?` if the format is known
only at runtime. Archive drivers provide read-only projections and lack a live writer identity.

```tcl
package require bigip::binding 2.0
if {$argc != 2} {error "usage: tclsh archive.tcl scf|ucs|qkview archive"}
lassign $argv format path
set driver [::bigip::Archive new $format $path]
set adaptor [::bigip::Adaptor new $driver]
try {
    set virtual [$adaptor virtual_server /Common/checkout]
    puts [[$virtual destination] address]
    set pool [$virtual pool]
    if {$pool ne {}} {puts [$pool path]}
} finally {
    $adaptor destroy
    $driver destroy
}
```

Select supported fields through [observe](observe.md).
