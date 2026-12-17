# Go tmsh driver over SSH

[Go adaptor](index.md) · [tmsh command pages](../../../../../reference/go/tmsh/index.html)

Use `transport.ReadDriver{Kind: transport.SSHDriver}` with `Host`, `Username`,
`Password` and `KnownHosts`. The default `Port` is 22.

The driver compares the host key with the key in the known-hosts file. If the
file has no key for the host, the driver records the key and connects. If the
keys are different, the driver refuses the connection.

To [write a secret](../../index.md#use-secrets), set `Secrets` to a `SecretResolver`.
The driver sends the value on the standard input of tmsh, and never in a command.

To read or change any component, [use a `TmshQuery` or a `TmshWriter`](../../index.md#use-any-tmsh-component).

To run tmsh over HTTPS, use `transport.TMSHOverREST` with a [REST driver](rest.md). That
driver cannot write a secret.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`.

<!-- example: tmsh Go -->

Give the driver to [Observe](observe.md) to read the fields of an object.
