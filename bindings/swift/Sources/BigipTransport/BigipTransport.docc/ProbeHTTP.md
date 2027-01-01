# Probe an application over HTTP

Collect response headers with an exact native protocol and pinned peer.

## Overview

Create an ``HTTPProbe/Request`` with an operator-provided vantage, the reviewed
scope revision, and a literal ``HTTPProbe/SocketAddress``. The request authority
sets the TLS verification name. HTTP/1.x also permits a separate Host override.

```swift
if let endpoint = HTTPProbe.SocketAddress("192.0.2.10:443") {
    let evidence = try await HTTPProbe.observe(.init(
        endpoint: endpoint, authority: "checkout.example",
        vantage: "support-eu1", scopeRevision: "checkout-v2",
        resource: "/health", wireProtocol: .http3, timeout: .seconds(2)
    ))
    print(evidence.status, evidence.peer, evidence.headersElapsed)
}
```

TLS verifies against public Web PKI roots by default. Provide exclusive PEM
roots for a private authority and, optionally, the expected leaf SHA-256
fingerprint. The result owns the actual peer, protocol, timestamps and
allowable headers. HTTP error and redirect statuses are returned as
evidence. The client issues a single request. A failed HTTP/3 connection
does not open a TCP connection.

The asynchronous method runs the native socket off the cooperative executor.
Cancellation before admission prevents dispatch. An admitted probe retains its
native deadline, and a cancelled task receives no evidence. Use
``HTTPProbe/observeBlocking(_:)`` when you own the blocking thread.
