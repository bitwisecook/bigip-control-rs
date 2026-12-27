# Tcl tmsh driver

[Tcl adaptor](index.md) · [tmsh command reference](../../../../../reference/tcl/tmsh/index.html)

Create a `::bigip::TmshDriver` with one of these connections:

- `::bigip::Connection ssh authority account knownHosts`. The library compares the host key with
  the stored key, and records the key of a new host in the same file.
- `::bigip::Connection shell_over_rest https`, which uses the shell of iControl REST. It needs a
  POST also for a read. It cannot write a secret, because the process list of the device would
  show it.

Give the driver to [`Adaptor open`](adaptor.md) to load and change typed objects. To read or
change any other component, use [`read` and `writer`](../../index.md#use-any-tmsh-component).
To write a secret over SSH, add the `secrets` resolver to the providers.
[Use secrets](../../index.md#use-secrets)

For WAF or ZoneRunner over the shell, keep `TmshDriver` bare and
[compose its operation routes](adaptor.md#compose-a-primary-driver-with-operation-routes)
before you register it.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. Then run
`tclsh bindings/tcl/examples/adaptor/object.tcl ssh ltm/pool /Common/web`. Use `shell` and not
`ssh` for iControl REST.

<!-- example: source bindings/tcl/examples/adaptor/object.tcl -->
