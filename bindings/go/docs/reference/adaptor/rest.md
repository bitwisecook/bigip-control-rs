# Go iControl REST driver

[Go adaptor](index.md) · [REST method reference](../../../../../reference/go/rest/index.html)

Use `transport.ReadDriver{Kind: transport.RESTDriver}` with `Host`, `Username` and
`Password`. The default port is 443 and the default timeout is 30 seconds. To
change them, set `Port` or `TimeoutSeconds`. If `VerifyTLS` is nil, the driver
validates the server certificate. The client sends the credentials to the bridge
on standard input.

To run tmsh through iControl REST, give this driver to `transport.TMSHOverREST`.

To [write a secret](../../index.md#use-secrets), set `Secrets` to a `SecretResolver`.
The text of a driver does not show its password or its resolver.

For an estate preview, use this driver for the authority whose writer is the
connected device. See
[PreviewEstateWithDrivers](../estate/preview-with-drivers.md).

## Inspect a catalogued route

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.

<!-- example: rest Go -->

The result contains the HTTP status, all the headers and the body. Examine the
status, because an error status is also a response. `Parameters` contains the
values for the template segments, in path order. The client accepts GET, HEAD
and OPTIONS. See [REST routes and
methods](../../../../../reference/go/rest/index.html).
