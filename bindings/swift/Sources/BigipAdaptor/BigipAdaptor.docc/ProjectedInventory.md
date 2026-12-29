# Project running REST inventory

Read selected catalogue fields in one partition with an explicit row budget.

Import `BigipAdaptor` to access the typed inventory extension on `RestDriver`.
Build an ``InventoryRequest`` with the authority, the catalogue kind and
the exact partition. Select the fields you need. An empty selection returns
identity and object generation.

```swift
let inventory = try await driver.inventory(
    InventoryRequest(authority: "site", kind: "ltm/monitor/http", partition: "Common",
                     fields: ["interval"], pageSize: 100, maxRows: 1000))
```

``RestInventory`` owns the typed observations along with the physical member,
software version, build and capture time. The SDK fails the read when the
collection exceeds the row budget. An omitted object is not proof of
absence. Use fresh adaptor evidence for checked changes.
