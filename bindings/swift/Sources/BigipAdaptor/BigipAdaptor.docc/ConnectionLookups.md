# Look up connections across both legs

Read the live connection table of a physical BIG-IP member with typed address and port selectors.

Call ``BigipDriver/RestDriver/lookupConnections(_:providers:)`` with a
``ConnectionLookup`` and a positive row budget. Select the client,
listener, translated source, or origin. Every row must match each selector.
Supply a route domain when it matters to the query.

```swift
import BigipAdaptor
import BigipDriver

if let client = IPAddress("192.0.2.80") {
    let query = ConnectionLookup(
        endpoints: [.client: .address(client, routeDomain: 7), .origin: .port(8443)],
        maxRows: 200
    )
    let sample = try await driver.lookupConnections(query)
    for connection in sample.connections {
        print(connection.client.ip, connection.origin?.ip as Any)
    }
}
```

The ``ConnectionLookupSample`` keeps the member identity, read time, exact
query, counters and warnings. An out-of-scope reply throws a typed integrity
error. Cancel the enclosing Swift task to end the read.
