# Tcl tmsh driver over SSH

[Tcl adaptor](index.md) · [tmsh command reference](../../../../../reference/tcl/tmsh/index.html)

Create a `TMSH` driver with `host`, `username`, `password` and
`known_hosts`. The optional port defaults to 22. The carrier verifies stored
host keys and records first-seen keys in the supplied store. The writer is
the configured host.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`.

<!-- example: tmsh Tcl -->

The adaptor uses fixed list commands for supported projections. For a live
tmsh read, select SSH. The `TMSH new options rest` form selects the REST utility carrier. It requires a POST, which the
native REST transport blocks.
