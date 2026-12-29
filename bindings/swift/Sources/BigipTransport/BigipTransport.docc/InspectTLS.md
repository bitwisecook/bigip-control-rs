# Inspect a verified TLS connection

Match served certificate evidence to the exact socket while the connection is open.

## Verify and inspect

Pass a literal socket address, DNS verification name, explicit PEM trust roots, and a timeout to `TLSHandshake.inspect`.
The closure sees the owned handshake and actual socket addresses through ``TLSHandshake/Connection``.

```swift
let inspection = try await TLSHandshake.inspect(
    endpoint, verificationName: "checkout.example", sni: .send, caPEM: caPEM, timeout: .seconds(5)
) { socket in
    let budget = try await socket.remaining()
    return try await readConnection(socket.local, socket.peer, timeout: budget)
}
```

The lookup in this example uses independently verified physical member identity and a
BIG-IP route domain from device configuration. Socket addresses report the actual IP
and port on the client. An IPv6 scope ID identifies an interface.

Await each read, write, or flush before starting another socket operation. To make a
management request, bound it with the connection's remaining deadline. The SDK closes
the socket before returning the handshake and closure result. Closure errors propagate
to the caller. A failed handshake skips the closure.

Cancelling an active inspection stops further socket operations and cancels the closure's
task. An I/O operation already in progress finishes within the original deadline.
A handshake already in progress finishes or expires under that same deadline.
