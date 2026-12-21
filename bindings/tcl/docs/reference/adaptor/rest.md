# Tcl iControl REST driver

[Tcl adaptor](index.md) · [REST method reference](../../../../../reference/tcl/rest/index.html)

Create an `IControlRest` driver with `host`, `username` and `password`.
The optional fields are `port` (443), `verify_tls` (true) and
`timeout_seconds` (30). The machine ID or the base MAC of the device identifies
the connected writer. With the subprocess bridge, the credentials go to standard
input.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.

<!-- example: rest Tcl -->

Pass the driver to [observe](observe.md) or
[Estate preview_with_drivers](../estate/preview-with-drivers.md).

For a secret field, open the adaptor with a `RestDriver` and a resolver in its providers,
then use a transaction. [Use secrets](../../index.md#use-secrets)
