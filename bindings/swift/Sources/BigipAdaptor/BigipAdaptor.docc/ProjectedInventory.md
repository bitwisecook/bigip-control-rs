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

## Inspect related captures in one snapshot

Call `RestDriver.inventorySnapshot(_:providers:)` with a projection for
each collection. Include `default-pool` in the listener projection, then
follow it against the captured pool observations.

```swift
let snapshot = try await driver.inventorySnapshot([
    InventoryRequest(authority: "site", kind: "ltm/virtual", partition: "Common",
                     fields: ["default-pool"]),
    InventoryRequest(authority: "site", kind: "ltm/pool", partition: "Common",
                     fields: ["description"]),
])
let listener = Key(kind: "ltm/virtual", name: "/Common/front")
switch try snapshot.link(from: listener, field: "default-pool") {
case .resolved(let pool):
    print(pool.key.name)
case .notLoaded:
    print("The capture did not establish the target")
case .notConfigured, .notFound:
    break
}
```

``InventorySnapshot/view`` retains the same immutable view and can outlive
the snapshot value. Exact lookups and link resolution run locally. Use
`member`, `version`, `build`, and `readAt` for the source and oldest
capture time. The captures may finish at different times. Duplicate
objects, mixed authorities, and changed member identity or build cause
assembly to fail.
