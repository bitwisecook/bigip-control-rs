# Read a BIG-IP snapshot in Go

Use `adaptor/native` through cgo. Its typed load blocks the caller and
takes a context. The returned view owns its snapshot.

[Adaptor architecture](../../../docs/design/api/adaptor.md) ·
[Object model](../../../docs/design/object-model.md#read-evidence-and-draft-changes) ·
[Observation](../../../docs/glossary.rst#term-Observation) ·
[View](../../../docs/glossary.rst#term-View)

<a id="observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An adaptor loads evidence into a view. A separate draft and preview lead to checked execution.](../../../docs/guides/observation-flow.svg)

[Read evidence](../../../docs/design/object-model.md#read-evidence-and-draft-changes) ·
[Draft a change](../../../docs/design/object-model.md#changes-to-objects) ·
[Inspect a preview](../../../docs/design/layers.md#see-the-preview)

## Read a listener and its pool

The sample uses a saved SCF as its source. Open an archive driver through
the adaptor. Load the virtual server and follow its default-pool link.
The load reads the source. Access to the returned view reads the saved
evidence in memory.

Use the observation to decide what to inspect next. To change
configuration, create a transaction against a writable authority. Use a
fresh load or checked preview when that change depends on current device
state. See [Errors and recovery](errors-and-recovery.md) for admission
and stale evidence.

<a id="load-the-linked-objects"></a>

```go
view, err := device.Load(ctx, native.LoadOptions{
    Kinds:  []string{objects.KindLTMVirtual},
    Follow: []string{"default-pool.monitor", "rules"},
})
```

Check `err` before using the view. On success, keep the view until the
last read, then call `Close`. The source closes independently of the view.
An absent link and an unread link have different errors.

[Native load](../../../go-api/adaptor/native/Device.html#Load) ·
[View close](../../../go-api/adaptor/native/View.html#Close)

## Run the archive example

Build the native library as described in the
[build guide](../../../docs/build-bindings.md). Run from the source root.

```sh
(cd bindings/go/examples &&
  go run ./adaptor/archive scf ../../../fixtures/archive-objects.scf)
```

Look for the default pool `/Tenant/App/backend` and the member address
`192.0.2.21` on port 8443. The sample reads the archive without a device.

[Download the example](../examples/adaptor/archive/main.go) ·
[Download the SCF](../../../fixtures/archive-objects.scf)

<a id="complete-archive-example"></a>

<details>
<summary>Complete Go example</summary>

<!-- example: source bindings/go/examples/adaptor/archive/main.go -->

</details>

## Project a running REST collection

Call `Inventory` on a native REST driver to select catalogue fields from
one partition.

```go
inventory, err := driver.Inventory(ctx, native.Providers{}, native.InventoryRequest{
    Authority: "site",
    Kind: "ltm/monitor/http",
    Partition: "Common",
    Fields: []string{"interval"},
    PageSize: 100,
    MaxRows: 1000,
})
```

After checking `err`, use the member, software version, build and capture
time to identify the source. Go owns the observations, so they remain
readable after the connection closes. Use the rows for discovery. A checked
change needs fresh evidence from the adaptor, and a missing row does not
establish absence.

### Inspect related captures in one snapshot

Call `InventorySnapshot` on the native REST driver with a projection for
each collection. Include `default-pool` in the listener projection, then
follow it against the captured pool observations.

```go
// Read the virtual servers and the pools one time, 100 objects at a time.
snapshot, err := driver.InventorySnapshot(ctx, native.Providers{},
    native.InventoryRequest{
        Authority: "site", Kind: "ltm/virtual", Partition: "Common",
        Fields: []string{"default-pool"}, PageSize: 100, MaxRows: 1000,
    },
    native.InventoryRequest{
        Authority: "site", Kind: "ltm/pool", Partition: "Common",
        Fields: []string{"description"}, PageSize: 100, MaxRows: 1000,
    },
)
if err != nil {
    return err
}
defer snapshot.Close()

// Follow the link from the virtual server to its pool. The link uses the snapshot.
pool, reason, err := snapshot.Link(
    native.Key{Kind: "ltm/virtual", Name: "/Common/front"}, "default-pool",
)
```

Check `err` before using the result. If the pool was outside the captured
scope, `pool` is nil and `reason` is `native.NotLoaded`. Both link and
keyed lookups use the same local view. The collections may have been read at
different times. Duplicate keys, conflicting authorities, and changed
physical identity or build cause the snapshot assembly to fail.

Use `Member`, `Version`, `Build`, and `ReadAt` for source provenance.
Closing the snapshot releases link resolution, while the copied observations
remain readable.

### Page through captured observations

`Scan` indexes the same pinned view. Its pages and coverage checks are local.
A nil `Fields` slice keeps all observed fields and an empty slice keeps identity
and provenance. `HasCoverage` reports whether the source proved coverage.
A nil next cursor marks only the end of this scan.

```go
// Go through the virtual servers of the snapshot, 100 at a time.
scan, err := snapshot.Scan(ctx, native.InventoryQuery{
    Kind: "ltm/virtual", Partition: "Common", Fields: []string{"default-pool"},
})
if err != nil {
    return err
}
defer scan.Close()

page, err := scan.Page(ctx, 100, nil)
if err != nil {
    return err
}
// The cursor is there only if there are more objects.
if page.Next != nil {
    defer page.Next.Close()
    nextPage, err := scan.Page(ctx, 100, page.Next)
    if err != nil {
        return err
    }
    fmt.Println(len(nextPage.Rows))
}
```

A scan can outlive its snapshot. Each page owns its copied rows. A cursor can
only resume its original scan, even if another scan shares the same revision.
If a page call is cancelled, reuse the cursor with a fresh context.

## Search the pinned inventory

`Search` uses the same revision, coverage and continuation rules as `Scan`.
Every criterion must match. A zero-value `InventoryDomain` searches every
written domain. Use `ExactInventoryDomain(0)` for explicit zero, or
`UnqualifiedInventoryDomain()` to match addresses written without a domain.

```go
// Find the virtual servers with almost this name, and with this address in route domain 42.
matches, err := snapshot.Search(ctx, native.InventorySearch{
    Kind: "ltm/virtual",
    Partition: "Common",
    Criteria: []native.InventoryCriterion{
        native.InventoryName("chekout", 1),
        native.InventoryAddress(netip.MustParseAddr("192.0.2.1"),
            "destination", native.ExactInventoryDomain(42)),
    },
})
if err != nil {
    return err
}
defer matches.Close()
// Show the names of the first 50.
page, err := matches.Page(ctx, 50, nil)
if err != nil {
    return err
}
if page.Next != nil {
    defer page.Next.Close()
}
for _, row := range page.Rows {
    fmt.Println(row.Key().Name)
}
```

Search compares observed typed fields without contacting the device.
`InventoryFieldEquals` compares exact SDK values, and
`InventoryFieldOpaque` searches the original text of an opaque field.
Incomplete evidence can yield no matches even if there are matching objects
outside the snapshot. Check `HasCoverage` before using an empty search result.
