# Inspect an iControl REST route

Send a read through a REST driver and keep the original HTTP response.

Import `BigipAdaptor` for the inspection extension on `RestDriver`. Pass
the catalogue template and supply unencoded path parameters in template
order. Use `URLQueryItem` from Foundation for query values. Repeated query
items are sent in the order you supply them.

```swift
import BigipAdaptor
import Foundation

let response = try await rest.inspect(
    .get, route: "/mgmt/tm/ltm/pool",
    query: [URLQueryItem(name: "$select", value: "fullPath,generation")],
    providers: providers)
print(response.status)
```

A ``RESTInspectionResponse`` retains the status, ordered headers and body
bytes, including when BIG-IP returns an HTTP error. Transport and request
failures throw a `BigipError`. Cancelling the task stops the native wait.

Use <doc:ProjectedInventory> for bounded collections of typed observations
with physical member and generation evidence.
