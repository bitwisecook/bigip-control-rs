# Go iControl REST driver

[Go adaptor](index.md) · [REST method reference](../../../../../reference/go/rest/index.html)

Make a connection with `native.HTTPS`, and put it in a `native.RestDriver`. The
authority contains the host and the port, such as `bigip.example:443`. At each
login, the driver asks `Providers.Credentials` for the password. The end of the
context is the limit of a call.

The certificate of a device must come from a public certificate authority. The
`CAFile` or `CAPEM` of the `TLSOptions` gives your own authorities, such as
that of your company, as a PEM file or PEM text. Then only those are trusted.
The first call fails with the code `bigip.transport.certificate` if the
certificate is not from them, or does not have the name or the address that you
connect to in its subject alternative name. The certificate that a new BIG-IP
makes for itself normally does not have it, so give the device its own
certificate first.

To run tmsh through iControl REST, use `native.ShellOverREST` with a
[TmshDriver](ssh.md).

To [write a secret](../../index.md#use-secrets), set `Providers.Secrets` to a
`SecretResolver`.

For an estate preview, put this driver in the `Drivers` of the connected
authority. See [Drivers.PreviewEstate](../estate/preview-with-drivers.md).

## Inspect a catalogued route

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run
`go run ./driver/inspect-rest GET /mgmt/tm/ltm/pool/{resource-id} /Common/backend`.

<!-- example: source bindings/go/examples/driver/inspect-rest/main.go -->

The result contains the HTTP status, all the headers and the body. Examine the
status, because an error status is also a response. `Parameters` contains the
values for the template segments, in path order. The driver accepts GET, HEAD
and OPTIONS. See [REST routes and
methods](../../../../../reference/go/rest/index.html).
