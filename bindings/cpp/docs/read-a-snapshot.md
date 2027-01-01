# Read a BIG-IP snapshot in C++

Use `bigip::Device` for the synchronous typed load. The view and its
objects keep their native handles through scope-based ownership.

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

```cpp
const auto view = device.load<ltm::Virtual>({"default-pool.monitor", "rules"});
const auto server = view.at<ltm::Virtual>("/Tenant/App/checkout");
const auto pool = server.default_pool();
```

Test the optional pool before use. The sample fixture has a known
pool. An unread link is a structured error. The view remains bound to
the saved evidence after the device handle closes.

[Native device](../../../c-family-api/classbigip_1_1Device.html) ·
[Archive example in Doxygen](../../../c-family-api/cpp_archive_example.html)

## Run the archive example

From the source root, set `BIGIP_SDK` to the SDK root. This is the Linux
compile command. See the [build guide](../../../docs/build-bindings.md)
for native dependencies.

```sh
c++ -std=c++17 -I"$BIGIP_SDK/include" bindings/cpp/examples/adaptor/archive.cpp \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o archive-cpp
./archive-cpp scf fixtures/archive-objects.scf
```

Look for the default pool `/Tenant/App/backend` and the member address
`192.0.2.21` on port 8443. The sample reads the archive without a device.

[Download the example](../examples/adaptor/archive.cpp) ·
[Download the SCF](../../../fixtures/archive-objects.scf)

<a id="complete-archive-example"></a>

<details>
<summary>Complete C++ example</summary>

<!-- example: source bindings/cpp/examples/adaptor/archive.cpp -->

</details>

## Project a running REST collection

With a native REST driver, select the catalogue fields and set a per-page
limit and a total row budget.

```cpp
const auto inventory = driver.inventory({
    "site", "ltm/monitor/http", "Common", {"interval"}, 100, 1000,
});
for (std::size_t i = 0; i < inventory.size(); ++i) {
    const auto row = inventory.at(i);
    const auto interval = row.field("interval");
    // Use the object key, generation, and selected field.
}
```

The result records the physical member, software version, build and capture
time. Keep it alive while using its observations. Use projected rows for
discovery. A checked change needs fresh evidence from the adaptor, and a
missing row does not establish absence.

## Read audit and LTM log evidence

Construct a `bigip::LogReader` with the verified origin of the native file
your host follows. Feed the input in chunks of at most 16 KiB. Each batch
owns its origin, receipt time and evidence, so it can outlive the reader.

```cpp
bigip::LogReader logs({bigip::LogSource::audit, "site",
                      {"machineId:lab", "21.1.0.4", "0.0.3"}});
auto batch = logs.push(chunk, received_at_ms);
for (const auto &hint : batch.evidence) {
    if (hint.pool) schedule_pool_refresh(batch.origin, *hint.pool);
}
```

Here, `chunk` holds bytes from the host transport and `received_at_ms`
is the host's receipt time in Unix milliseconds. An oversized line produces
an `oversize_frame` gap. On transport loss, call `logs.interrupted(received_at_ms)`
and reconcile the affected source before resuming at a fresh line boundary.


### Inspect related captures in one snapshot

Read listener and pool projections from the same authority and physical
member. Include `default-pool` in the listener projection. Build one view
for subsequent inspection.

```cpp
auto snapshot = bigip::InventorySnapshot::from({std::cref(listeners), std::cref(pools)});
auto view = snapshot.view();
const auto link = snapshot.link(listener_key, "default-pool");
if (link.state == bigip::InventorySnapshot::LinkState::resolved) {
    auto pool = link.target->key();
}
```

The view shares ownership of the snapshot. Keep the snapshot alive while
using a borrowed link target. A pool outside the captured scope remains
`not_loaded`. These lookups send no device requests. Capture times may differ.

### Page through a snapshot

Start a scan with `InventorySnapshot::scan` and query it with a positive page
size. A scan retains its view and can outlive the snapshot. Omitting the
field list keeps every observed field. Supplying an empty field list keeps
identity and provenance.

```cpp
auto scan = snapshot.scan({"ltm/pool", "Common"});
auto first = scan.page(100);
if (auto cursor = first.next()) {
    auto second = scan.page(100, &*cursor);
}
```

`InventoryPage::next` gives an owning continuation usable after the page is
released. Use it with its original scan. The page owns its observations.
`InventoryScan::has_coverage` reports source coverage separately from page
exhaustion. A projected REST snapshot can exhaust its pages with unknown
collection coverage.

## Refresh selected inventory collections

Capture a fixed plan using `driver.inventory_set(requests)`. The returned
`InventorySet` owns the connection and verifies the original member and build
on subsequent reads. Pass the affected collection scopes to `refresh`. Use
`projection` when you need the observation time for one collection.

```cpp
auto inventory = driver.inventory_set({
    {"east-a", "ltm/pool", "Common", {"description"}},
    {"east-a", "ltm/virtual", "Common", {"default-pool"}},
});
auto before = inventory.snapshot();
inventory.refresh({{"ltm/pool", "Common"}});
auto after = inventory.snapshot();
```

`before` and any scan opened from it retain their original revision. The
virtual-server collection keeps its original observation time. If refresh
throws, the set still exposes its previous revision.
