# Transport

[Stack manual](README.md) · [Transport API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/transport/index.html)

The HTTP transport connects to one HTTPS management origin and sends requests
that are relative to that origin. It returns an HTTP status, headers and
bytes. The iControl REST protocol layer interprets these bytes. Use
`Transport` to supply a recorded exchange in tests, or to implement a
different carrier with the same contract.

## Connection and authentication

| Input | Behaviour |
| --- | --- |
| Management authority | A host and an optional port, such as `bigip.example.net:443`. You supply the credentials separately. The targets of collection pages must stay on the management origin. |
| TLS | Verification is on by default. An authority identifies where to connect. The managed layer examines the device identity separately. |
| Anonymous, Basic, caller token | The transport sends these to the selected origin. The caller owns the lifetime of a token that it supplies. |
| Managed token | The transport does the login, the refresh before expiry and the explicit revocation on close. An expired password and a role denial use different paths. |
| Deadlines and limits | The defaults are five seconds to connect, 30 seconds overall, and a 16 MiB response limit. The connect limit and the overall limit are separate. |

`Client::new` builds the transport and does not read an object. The example
uses a token that the caller supplies, and it gives the session ownership to
the protocol adaptor.

[Rust example](../../crates/bigip-control/docs/stack-examples.md#transport)

## Delivery and retry

| Delivery | Meaning for the caller |
| --- | --- |
| `NotSent` | The library can prove that it did not send the request bytes. Examples are failures of request construction and of the connection. |
| `MaybeDelivered` | It is possible that the device received the request. A reset during the exchange or an unreadable response can leave the result unknown. |
| `Answered` | An answer arrived. Interpret it with the operation decoder, even when its HTTP status is 2xx. |

By default, the native transport accepts GET, HEAD and OPTIONS for ordinary
requests. It rejects other methods before it sends them. `Access::ReadWrite` in
the options
[permits all methods](rest-protocol.md#permit-changes). There are two exceptions
to the default. Managed
authentication does its own login and token revocation exchanges. The protocol
layer can send a typed, read-only
[`tmsh list`](managed-appliance.md#read-an-object-or-stats) as a POST.

The transport sends a request one time. The
[protocol adaptor](rest-protocol.md#read-retries) owns the limited read
retries. A connect timeout or a completed TLS handshake does not show which
device later answered an object read. If a decision depends on that identity,
use the managed device snapshot.

For a custom transport, implement `send` and keep the headers and the body.
Make sure that pagination stays on the same authority. Configure scripted
fixture capabilities only for fixtures. Tokens and the bodies of requests and
responses can contain secrets. When you build a test fixture, record sanitised
exchanges.
[Client and delivery contract](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-rest-response-contract.md#delivery)
