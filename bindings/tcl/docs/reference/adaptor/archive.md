# Tcl archive drivers

[Tcl adaptor](index.md)

Use `SCF new path`, `UCS new path` or `QKView new path`. For an encrypted UCS,
pass an options dictionary with `passphrase`. If you know the format only when
the script runs, use `::bigip::Archive new format path ?options?`.

Archive drivers are read-only. Their observations have no live writer identity.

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

To select the fields to read, use [observe](observe.md).
