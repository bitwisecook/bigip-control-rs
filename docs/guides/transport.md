# Transport

[Stack manual](README.md) · [Transport API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/transport/index.html)

The HTTP transport connects to one HTTPS management origin and sends
origin-relative requests. It returns an HTTP status, headers and bytes.
The iControl REST protocol layer interprets these bytes. Use
`Transport` to supply a recorded exchange in tests or to implement another
carrier with the same contract.

## Connection and authentication

| Input | Behaviour |
| --- | --- |
| Management authority | A host and optional port, such as `bigip.example.net:443`. Credentials are supplied separately. Paging targets must remain on the management origin. |
| TLS | Verification is on by default. An authority identifies where to connect. The managed layer separately verifies the device identity. |
| Anonymous, Basic, caller token | Passed to the selected origin. The caller owns the lifetime of a supplied token. |
| Managed token | The transport handles login, refresh before expiry and explicit revocation on close. An expired password and a role denial take different paths. |
| Deadlines and limits | Defaults are five seconds to connect, 30 seconds overall, and a 16 MiB response limit. Keep connect and overall limits separate. |

`Client::new` builds the transport without needing to read an object. This
example uses a token supplied by the caller and transfers session ownership to
the protocol adapter.

[Rust example](../../crates/bigip-control/docs/stack-examples.md#transport)

## Delivery and retry

| Delivery | Meaning for the caller |
| --- | --- |
| `NotSent` | The library can establish that request bytes were never sent. Examples include request construction and connection failures. |
| `MaybeDelivered` | The appliance may have received the request. A reset during exchange or an unreadable response can leave the outcome unknown. |
| `Answered` | An answer arrived. Interpret it with the operation decoder even when its HTTP status is 2xx. |

By default, the native transport accepts GET, HEAD and OPTIONS for ordinary
requests, and rejects other methods before sending. `Access::ReadWrite` in the
options [permits all methods](rest-protocol.md#permit-changes).
Managed authentication handles
its own login and token revocation exchanges.

The transport sends once. The [protocol adapter](rest-protocol.md#read-retries)
owns bounded read retries. Neither a connect timeout nor a completed TLS
handshake establishes which device eventually answered an object read.
Use the managed device snapshot when a decision depends on that identity.

For a custom transport, implement `send`, retain headers and body, and
ensure pagination stays on the same authority. Configure scripted fixture
capabilities only for fixtures. Tokens and request or response bodies can
contain secrets. Record sanitised exchanges when building a test fixture.
[Client and delivery contract](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-rest-response-contract.md#delivery)
