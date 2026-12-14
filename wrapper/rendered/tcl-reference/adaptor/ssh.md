# Tcl tmsh driver over SSH

[Tcl adaptor](index.md) · [tmsh command reference](../tmsh/index.html)

Create a `TMSH` driver with `host`, `username`, `password` and
`known_hosts`. The optional port defaults to 22. The carrier verifies stored
host keys and records first-seen keys in the supplied store. The writer is
the configured host.

```tcl
set driver [::bigip::TMSH new [dict create host ltm.example.net username reader \
    password $password known_hosts [file join $::env(HOME) .ssh known_hosts]]]
```

The adaptor uses fixed list commands for supported projections. For a live
tmsh read, select SSH. The `TMSH new options rest` form selects the REST utility carrier. It requires a POST, which the
native REST transport blocks.
