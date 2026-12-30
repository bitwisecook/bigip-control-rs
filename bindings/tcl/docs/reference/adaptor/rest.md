# Tcl iControl REST driver

[Tcl adaptor](index.md) · [REST method reference](../../../../../reference/tcl/rest/index.html)

Create a `::bigip::RestDriver` with an HTTPS connection. `::bigip::Connection https` takes the
authority with its port, the account and `-verify_tls`, which is 1 by default. The connection
holds no password. The `credentials` command of the providers gives it at each login.

The certificate of a device must come from a public certificate authority. The option
`-ca_file` or `-ca_pem` gives your own authorities, such as that of your company, as a PEM
file or PEM text. Then only those are trusted. The first call fails with the code
`bigip.transport.certificate` if the certificate is not from them, or does not have the name
or the address that you connect to in its subject alternative name. The certificate that a
new BIG-IP makes for itself normally does not have it, so give the device its own
certificate first.

Give the driver to [`Adaptor open`](adaptor.md) to load and change typed objects, or to
[Estate preview_with_drivers](../estate/preview-with-drivers.md). The driver also has raw methods,
which take `-providers` and `-timeout ms`:

- `route template` gives a [route of the catalogue](rest-inspect.md).
- `sample_timing rule` and `sample_connections port` [sample statistics](../profiler.md).
- `lookup_connections endpoints max_rows` [reads a scoped live connection table](../../index.md#look-up-connections-across-both-legs).
- `declared_applications`, `declared_application` and `check_declared`
  [read declared applications](../../index.md#plan-a-declared-application).

This script reads one object. Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`tclsh bindings/tcl/examples/adaptor/object.tcl rest ltm/virtual /Common/checkout`.

<!-- example: source bindings/tcl/examples/adaptor/object.tcl -->

The examples open the connection with this script:

<!-- example: source bindings/tcl/examples/connect.tcl -->

## Read RRD history

Call rrd_history with a dataset (cpu, memory, throughput or connections),
an exclusive start and inclusive end in Unix seconds, and a positive
resolution in seconds. The login needs access to the REST shell utility.

The driver owns the RrdSample and verifies its device before and after the
read. The history contains ordered columns, an optional observed cadence in
seconds, and timestamped rows. Within each values list, an empty element
represents an unknown reading and zero is a measured value.
