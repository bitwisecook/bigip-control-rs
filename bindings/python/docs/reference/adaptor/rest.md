# Python REST driver

[Python adaptor](index.md) · [REST method reference](../../../../../reference/python/rest/index.html)
[`RestDriver`](../../../../../python-api/api/bigip_control.RestDriver.html#bigip_control.RestDriver) · [`Route`](../../../../../python-api/api/bigip_control.driver.rest.Route.html#bigip_control.driver.rest.Route) · [Adaptor in the architecture](../../../../../docs/design/layers.md#the-adaptor)

## Choose typed or native REST reads

The iControl REST [driver](../../../../../docs/glossary.rst#term-Driver) fetches native responses over an HTTPS [transport](../../../../../docs/glossary.rst#term-Transport). Use an adaptor to project ordinary object reads into the common model. Use a route directly to inspect the native response.

<a id="rest-diagram"></a>

<!-- diagram: linked control-layers -->

![The host calls an estate or application layer, which sends the checked plan through execution and the adaptor.](../../../../../docs/guides/control-layers.svg)

```python
# The connection has no password. The function "credentials" gives it at each login.
driver = RestDriver(Connection.https(authority, account))
providers = Providers(credentials=credentials)
```

The credentials function receives the authority and account when the REST driver
logs in. For an estate authority, use the device identity as its writer.
For a device with a certificate from your own authority, add
`ca_file="company-ca.pem"` to `Connection.https`.

[Observations](../../adaptor.md#observations) · [Preview an estate with drivers](../estate/preview-with-drivers.md)

## Inspect a catalogued route

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`python inspect_rest.py GET /mgmt/tm/ltm/pool/{resource-id} /Common/web`.

<!-- example: source bindings/python/examples/driver/inspect_rest.py -->

The result has the native HTTP status, the header pairs and the body. A header name
can occur more than one time. Examine the status before you use the body. Only GET,
HEAD and OPTIONS are available.
[REST routes and methods](../../../../../reference/python/rest/index.html)

A `Route` holds the driver, the template, the providers and an optional `timeout` in
seconds. Pass the resource keys to `get`, `head` or `options`, in the order of the
template.

- `select` gives the field names.
- `top` limits the number of items on the first page.
- `query` gives the other native options.

The response has `status`, `headers`, the raw `content`, `text` and `json()`. For
common objects, use the [typed classes](../../adaptor.md#typed-classes-for-each-kind)
instead.


## Project a running REST collection

```python
from bigip_control.driver.rest import inventory

snapshot = inventory(
    driver, authority="site", kind="ltm/monitor/http", partition="Common",
    fields=("interval",), page_size=100, max_rows=1000, providers=providers,
)
```

The snapshot carries the verified member, software version, build, and a
UTC capture time. Each observation owns its native fields and generation.
Use the rows for discovery and load fresh adaptor evidence for checked
changes. A missing row does not establish absence.

## Read RRD history

Use `bigip_control.driver.rest.rrd_history(driver, query, providers=providers)`
with an `RRDQuery` for CPU, TMM memory, throughput, or connections. Set
timezone-aware, whole-second dates for the exclusive start and inclusive
end, along with a requested archive resolution. Use a trusted REST
connection and a login with access to the device's shell utility.

The sample owns its rows and records the verified physical member, software
build, UTC read start, and observed cadence where known. Each consolidated
row has one value for each column. Unknown values are `None` and an observed
zero is `0.0`. Set `timeout` in seconds to limit the wait.

## Export original RRD files

Use `Device.rrd_archive(expected, request, provider)` or await the same method
on an `AsyncDevice`. Create an `RRDArchiveOrigin` holding the authority,
physical identity and boot from a trusted observation. Choose an `RRDDataset`
and a positive byte ceiling in an `RRDArchiveRequest`. The
`bigip_control.profile.rrd_archive` types describe the provider, its receipt
and the returned archive.

```python
from bigip_control.driver.rest import RRDDataset
from bigip_control.profile.rrd_archive import RRDArchiveRequest

request = RRDArchiveRequest(RRDDataset.CPU, max_bytes=8 * 1024 * 1024)
archive = device.rrd_archive(expected, request, provider, timeout=10)
print(archive.receipt.sha256, archive.receipt.length)
```

The provider owns the pinned authenticated connection and verifies the account
can read the dataset. Resolve the file for the exact build, open a regular
file without following a symlink, and check its size on the opened object.
Supply either an immutable consistent snapshot or a descriptor protected by
verified coordination with the writer. A generic download or a metadata
comparison cannot establish consistency. The stock REST history reader
returns consolidated rows. Raw file export requires this explicit provider.

The SDK reads no more than 64 KiB per callback and requests a single sentinel
byte at the ceiling to confirm EOF. The stream returns its receipt after EOF
and is closed on success or failure. The SDK compares authority, member,
build and boot before and after the transfer and verifies consistency,
dataset, byte count, SHA-256 and the format marker before exposing
`archive.data` as immutable `bytes`.

Synchronous providers implement ordinary methods. With `AsyncDevice`, provider
methods may also be coroutines, which run on the initiating asyncio loop.
Synchronous callbacks can run on a worker thread. A cancelled wait or a
synchronous timeout prevents publication and the SDK closes the stream once
the active callback returns. Bound the provider's I/O and keep the asyncio
loop running until asynchronous cleanup finishes.

### Inspect related captures in one snapshot

Call `inventory_snapshot` with a projection for each collection. Include
`default-pool` in the listener projection, then follow it against the captured
pools.

```python
from bigip_control.driver.rest import InventoryRequest, inventory_snapshot

# Read the virtual servers and the pools one time.
snapshot = inventory_snapshot(driver, [
    InventoryRequest("site", "ltm/virtual", "Common", ("default-pool",)),
    InventoryRequest("site", "ltm/pool", "Common", ("description",)),
])
listener = snapshot.view.get("ltm/virtual", "/Common/front")
if listener is not None:
    # Follow the link from the virtual server to its pool. The link uses the snapshot.
    link = snapshot.link(listener.ref, "default-pool")
    if link.target is not None:
        print(link.target.name)
```

`snapshot.view` owns the same captured observations and supports typed object
lookups. If the pool was outside the capture, the link has no target and its
reason is `not-loaded`. The view and link lookups send no requests. Use
`member`, `version`, `build`, and `read_at` to identify the source and oldest
capture time. Duplicate keys, conflicting authorities, and changed member or
build cause assembly to fail.


## Page a captured inventory

Index a local query on the snapshot. Omitting `fields` preserves all observed
fields. An empty sequence keeps identity and provenance.

```python
scan = snapshot.scan("ltm/virtual", partition="Common", fields=("default-pool",))
page = scan.page(100)
for row in page.rows:
    print(row.key.name, row.field("default-pool").value)

if page.next is not None:
    following = scan.page(100, after=page.next)
```

A scan can outlive the snapshot. Pages contain owned observations. A cursor can
resume only its original scan, even when two scans share a revision. A `None`
continuation marks exhaustion of the local scan.
Check `scan.has_coverage` separately to see whether the source proved coverage.
A timed-out page leaves its input cursor usable for retry.

## Refresh selected inventory collections

Use `inventory_set` to capture a fixed plan on one REST member. Call
`refresh` with the exact kinds and partitions affected by an audit event. It
rereads those collections with the original field projections and row budgets,
then publishes one revision. A failed or timed-out refresh leaves the previous
revision available.

```python
from bigip_control.driver.rest import InventoryRequest, InventoryScope, inventory_set

captured = inventory_set(driver, [
    InventoryRequest("east-a", "ltm/pool", "Common", ("description",)),
])
scope = InventoryScope("ltm/pool", "Common")
captured.refresh([scope], timeout=3)
snapshot = captured.snapshot()
pool_capture = captured.projection(scope)
```

`snapshot` opens an immutable view for local scans and links. `projection`
returns one collection's retained observations and original capture time.
Both operations are local. Earlier snapshots, scans and projections can
outlive the set. Each continuation belongs to the scan that produced it.

## Search the pinned inventory

Use typed criteria to locate observations on the same captured revision.
Every criterion must match. Neither search nor paging contacts the device.

```python
from bigip_control.driver.rest import InventoryAddress, InventoryField, InventoryName

# Find the virtual servers with almost this name, with this address and with this pool.
matches = snapshot.search(
    InventoryName("chekout", max_edits=1),
    InventoryAddress("192.0.2.1", "destination", route_domain=42),
    InventoryField("default-pool", "/Common/checkout"),
    kind="ltm/virtual",
    partition="Common",
)
# Show the names of the first 50. The search uses the snapshot.
page = matches.page(50)
for row in page.rows:
    print(row.key.name)
```

An explicit route domain, including zero, matches the written value in the
observation. Use `"unqualified"` for addresses without a written domain. The
default `"any"` searches across domains while retaining each object's identity.
Check `matches.has_coverage` independently of `page.next` when interpreting
an empty result.
