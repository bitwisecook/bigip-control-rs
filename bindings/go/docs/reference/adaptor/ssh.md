# Go tmsh driver over SSH

[Go adaptor](index.md) · [tmsh command pages](../../../../../reference/go/tmsh/index.html)

Make a connection with `native.SSH`, and put it in a `native.TmshDriver`. The
arguments are the authority, such as `bigip.example:22`, the account and the path
of an OpenSSH known-hosts file. At each login, the driver asks
`Providers.Credentials` for the password.

The driver compares the host key with the key in the known-hosts file. If the
file has no key for the host, the driver records the key and connects. If the
keys are different, the driver refuses the connection.

To [write a secret](../../index.md#use-secrets), set `Providers.Secrets` to a
`SecretResolver`. The driver sends the value on the standard input of tmsh, and
never in a command.

To read or change any component, [use a `TmshQuery` or a `TmshWriter`](../../index.md#use-any-tmsh-component).

To run tmsh over HTTPS, give an HTTPS connection to `native.ShellOverREST`. That
driver cannot write a secret.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. From
`bindings/go/examples`, run
`go run ./adaptor/object -from ssh ltm/pool /Common/backend`.

<!-- example: source bindings/go/examples/adaptor/object/main.go -->
