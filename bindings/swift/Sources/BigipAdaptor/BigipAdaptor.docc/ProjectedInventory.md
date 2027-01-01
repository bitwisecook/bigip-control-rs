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
// Read the virtual servers and the pools one time.
let snapshot = try await driver.inventorySnapshot([
    InventoryRequest(authority: "site", kind: "ltm/virtual", partition: "Common",
                     fields: ["default-pool"]),
    InventoryRequest(authority: "site", kind: "ltm/pool", partition: "Common",
                     fields: ["description"]),
])
// Follow the link from the virtual server to its pool. The link uses the snapshot.
let listener = Key(kind: "ltm/virtual", name: "/Common/front")
switch try snapshot.link(from: listener, field: "default-pool") {
case .resolved(let pool):
    print(pool.key.name)
// The snapshot does not have enough data to find the pool.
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

## Page a captured inventory

Index a local query with an ``InventoryQuery``. Omit the field selection to
keep all observed fields or pass an empty array to keep identity and provenance.

```swift
// Go through the virtual servers of the snapshot, 100 at a time.
let scan = try await snapshot.scan(InventoryQuery(
    kind: "ltm/virtual", partition: "Common", fields: ["default-pool"]))
let first = try await scan.page(limit: 100)
for row in first.rows {
    print(row.key.name)
}
// The cursor is there only if there are more objects.
if let cursor = first.next {
    let second = try await scan.page(limit: 100, after: cursor)
    print(second.rows.count)
}
```

An ``InventoryScan`` can outlive its snapshot. Each ``InventoryPage`` owns
its rows and optional ``InventoryCursor``. A cursor resumes only its original
scan. Cancellation leaves the cursor usable for retry with a fresh task.
A nil cursor marks the end of the local scan. Check `scan.hasCoverage`
separately for source coverage.

## Refresh selected inventory collections

Use `RestDriver.inventorySet(_:providers:)` to retain a fixed capture plan
on one verified member and running build. Pass the affected collection scopes
to ``InventorySet/refresh(_:)`` after an audit event. A successful refresh
publishes one revision. A failed or cancelled call keeps the prior revision
available.

```swift
// Read the pools of Common, and keep them in a set.
let set = try await driver.inventorySet([
    InventoryRequest(authority: "site", kind: "ltm/pool", partition: "Common",
                     fields: ["description"]),
])
// Read the same pools again.
let scope = InventoryScope(kind: "ltm/pool", partition: "Common")
try await set.refresh([scope])
// A snapshot does not change, also when the set reads again.
let snapshot = try await set.snapshot()
let poolCapture = try set.projection(scope)
print(poolCapture.readAt)
```

``InventorySet/projection(_:)`` copies one collection and its original capture
time. ``InventorySet/snapshot()`` returns the current immutable view for
local scans and links. Earlier views and scans keep their revision and can
outlive the set. Untouched collections keep their capture times.

## Search a captured inventory

Use ``InventorySnapshot/search(_:)`` to combine fuzzy names, typed or opaque
field comparisons, and IP addresses on the same captured revision.

```swift
let matches = try await snapshot.search(InventorySearch(
    criteria: [.name("checkot", maxEdits: 1), .address("192.0.2.1", routeDomain: .exact(42))],
    kind: "ltm/virtual", partition: "Common", fields: ["destination"]))
let page = try await matches.page(limit: 50)
```

An address predicate with no field searches across captured fields.
The output projection controls which fields are returned. Continue with
`page.next` on the same scan, and consult `matches.hasCoverage` separately.
