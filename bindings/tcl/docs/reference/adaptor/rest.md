# Tcl iControl REST driver

[Tcl adaptor](index.md) · [REST method reference](../../../../../reference/tcl/rest/index.html)

Create a `::bigip::RestDriver` with an HTTPS connection. `::bigip::Connection https` takes the
authority with its port, the account and `-verify_tls`, which is 1 by default. The connection
holds no password. The `credentials` command of the providers gives it at each login.

Give the driver to [`Adaptor open`](adaptor.md) to load and change typed objects, or to
[Estate preview_with_drivers](../estate/preview-with-drivers.md). The driver also has raw methods,
which take `-providers` and `-timeout ms`:

- `route template` gives a [route of the catalogue](rest-inspect.md).
- `sample_timing rule` and `sample_connections port` [sample statistics](../profiler.md).
- `declared_applications`, `declared_application` and `check_declared`
  [read declared applications](../../index.md#plan-a-declared-application).

This script reads one object. Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`tclsh bindings/tcl/examples/adaptor/object.tcl rest ltm/virtual /Common/checkout`.

<!-- example: source bindings/tcl/examples/adaptor/object.tcl -->

The examples open the connection with this script:

<!-- example: source bindings/tcl/examples/connect.tcl -->
