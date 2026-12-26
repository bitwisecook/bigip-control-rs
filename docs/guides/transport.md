# Transport

[Stack manual](README.md) · [Transport API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/transport/index.html)

The HTTP transport connects to one HTTPS management origin and sends requests
that are relative to that origin. It returns an HTTP status, headers and
bytes. The iControl REST protocol layer interprets these bytes. Use
`HttpExchange` to supply a recorded exchange in tests, or to implement a
different carrier with the same contract.

## Provide a carrier that preserves delivery evidence

Supply a trusted origin or a pinned host identity. Carry the prepared request once. Return the native response or the available [delivery](../glossary.rst#term-Delivery) evidence so the driver and executor can decide how to proceed.

<a id="guide-transport-flow-diagram"></a>

<!-- diagram: linked control-layers -->

![A native driver uses its transport below the adaptor. Execution owns whether an attempt proceeds.](control-layers.svg)

[Delivery and recovery](../design/execution-contracts.md#delivery-and-recovery) · [Python HTTP exchange](../../bindings/python/docs/index.md#write-an-exchange-in-python) · [Diagram source](control-layers.dot)

## Connection and authentication

| Input | Behaviour |
| --- | --- |
| Management authority | A host and an optional port, such as `bigip.example.net:443`. You supply the credentials separately. The targets of collection pages must stay on the management origin. |
| TLS | Verification is on by default. An authority identifies where to connect. The driver checks the device identity separately. |
| Anonymous, Basic, caller token | The REST session adds the selected credentials to requests. The caller owns the lifetime of a token that it supplies. |
| Managed token | The REST session does the login, the refresh before expiry and the explicit revocation on close. An expired password and a role denial use different paths. |
| Too many tokens | BIG-IP refuses a login when the account has its maximum number of tokens. The error is `bigip.rest.token-limit`, not a wrong password. Close other sessions of the account, or use one session for more work. |
| Deadlines and limits | The defaults are five seconds to connect, 30 seconds overall, and a 16 MiB response limit. The connect limit and the overall limit are separate. |

`Https::new` constructs the transport. The REST driver accepts a session over
that transport, or an `HttpExchange` supplied by the host.

[Rust example](../../crates/control/docs/stack-examples.md#transport)

## Delivery and retry

| Delivery | Meaning for the caller |
| --- | --- |
| `NotSent` | The library can prove that it did not send the request bytes. Examples are failures of request construction and of the connection. |
| `MaybeDelivered` | It is possible that the device received the request. A reset during the exchange or an unreadable response can leave the result unknown. |
| `Answered` | An answer arrived. Interpret it with the operation decoder, even when its HTTP status is 2xx. |

The REST driver prepares the method and request target. Checked mutations go
through the adaptor and executor, which verify qualification, preview approval
and the current baseline before sending the change.

The transport sends a request one time. The
[protocol adaptor](rest-protocol.md#read-retries) owns the limited read
retries. A connect timeout or a completed TLS handshake does not show which
device later answered an object read. If a decision depends on that identity,
use an identity-pinned driver read.

For a custom transport, implement `exchange` and keep the headers and the body.
Make sure that pagination stays on the same authority. Configure scripted
fixture capabilities only for fixtures. Tokens and the bodies of requests and
responses can contain secrets. When you build a test fixture, record sanitised
exchanges.
[Client and delivery contract](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-rest-response-contract.md#delivery)
