# Tcl tmsh driver over SSH

[Tcl adaptor](index.md) · [tmsh command reference](../tmsh/index.html)

Use a driver dictionary with `kind ssh`, `host`, `username`, `password` and
`known_hosts`. The optional port defaults to 22. The carrier verifies stored
host keys and records first-seen keys in the supplied store. The writer is
the configured host.

```tcl
set driver [dict create kind ssh host ltm.example.net username reader \
    password $password known_hosts ~/.ssh/known_hosts]
```

The adaptor uses fixed list commands for supported projections. For a live
tmsh read, select SSH. The REST utility carrier requires a POST, which the
native REST transport blocks.
