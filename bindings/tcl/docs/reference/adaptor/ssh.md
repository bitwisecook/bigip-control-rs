# Tcl tmsh driver over SSH

[Tcl adaptor](index.md) · [tmsh command reference](../../../../../reference/tcl/tmsh/index.html)

Create a `TMSH` driver with `host`, `username`, `password` and
`known_hosts`. The default port is 22. The driver compares the host key with the
stored key. It records the key of a new host in the same store. The writer is
the configured host.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`.

<!-- example: tmsh Tcl -->

The managed objects use fixed list commands. To read or change any other component,
[use the `tmsh` methods of the adaptor](../../index.md#use-any-tmsh-component). To use the
iControl REST utility instead of SSH, use `TMSH new options rest`. The REST utility needs
a POST also for a read.

To write a secret over SSH, add the option `-secrets` with a resolver. The REST utility
cannot write one, because the process list of the device would show it.
[Use secrets](../../index.md#use-secrets)
