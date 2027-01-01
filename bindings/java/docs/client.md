# Client

[Java manual](index.md#api-reference) · [Binding layers](../../../docs/design/layers.md#bindings)

Use `Client` to run version 1 JSON requests that require no device. The client
loads the JNI library on its first call and runs each request in your JVM.
Use [the adaptor](index.md#open-the-front-door) for connected reads and changes.

## Constructor Details

### Client

Create the client with `new Client()`.

## Method Details

### invoke

Parse a monitor policy locally.

```java
import io.github.bitwisecook.bigip.Client;

var client = new Client();
var reply = client.invoke(
    "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}");
System.out.print(reply);
```

The reply is one line of JSON with a `result` or an `error` and the catalogue
digest. Run the [complete file-based example](../examples/BigipLayers.java)
with the JNI library on `java.library.path`.

## Request limits and interruption

- `invoke(String)` encodes a request in UTF-8. `run(byte[]...)` joins UTF-8
  byte parts in order and leaves the caller's arrays intact.
- A request can contain up to 16 MiB. The native protocol returns an error
  envelope for malformed or oversized input.
- The reply can contain up to 64 MiB including the final newline. The client
  throws `IOException` if the native call fails or the reply exceeds that limit.
- An interrupt before dispatch or when the native call returns throws
  `InterruptedException`. An interrupt during a native call lets that call
  complete.

## Project a running REST collection

With a native REST driver, select the catalogue fields and set the limits
before starting the read.

```java
var selection = new InventoryRequest(
    "site", "ltm/monitor/http", "Common", List.of("interval"), 100, 1000);
var inventory = driver.inventory(selection, providers).join();
```

Java copies the observations out of the native result. The inventory includes
the physical member, software version, build and capture time. The future
can be cancelled while the operation is waiting. Use the rows for discovery
and obtain fresh adaptor evidence for checked changes.

## Read audit and LTM log evidence

Bind a reader to the verified member and the native log file supplied by
your transport. Feed it ordered chunks of up to 16 KiB with the host's
receipt time.

```java
var origin = new LogReader.Origin(LogReader.Source.AUDIT, authority, member, version, build);
try (var reader = new LogReader(origin)) {
    var batch = reader.push(bytes, receivedAt);
    for (var event : batch.evidence()) {
        // Use event.kind() and any exact pool or member key to scope a fresh read.
    }
}
```

Import `io.github.bitwisecook.bigip.adaptor.LogReader`. Java owns the returned
evidence after the reader closes. Call `interrupted(receivedAt)` when the
transport loses continuity, reconcile the affected source, and resume at a
known record boundary.

## Read RRD history

Use RestDriver.rrdHistory with an RrdQuery for CPU, TMM memory, throughput,
or connections. Give it whole-second Instant values for the exclusive
start and inclusive end, and a requested archive resolution in seconds.
The trusted REST connection must have access to the device's shell utility.

The future returns an immutable RrdSample with the verified physical
member, software build, read start time, and observed cadence where known.
Each row has two OptionalDouble readings in the reported column order.
An empty reading is unknown. An observed zero is present.
Cancelling the future cancels the native wait.

## Export original RRD files

Use the adaptor's `Device.rrdArchive` for the original database image.
`AsyncDevice.rrdArchive` returns a cancellable future with the same result.

```java
var request = new RrdArchive.Request(RrdDataset.CPU, 2 * 1024 * 1024);
var archive = adaptor.device("east").rrdArchive(origin, request, provider);
ByteBuffer original = archive.bytes();
RrdArchive.Receipt evidence = archive.receipt();
```

Supply an `RrdArchive.Origin` with the authority, physical member, version,
build and boot identifier. The `RrdArchive.Provider` must use the same
authenticated member, open a verified immutable or coordinated snapshot,
and return a receipt after the stream reaches EOF. Close the stream and
release snapshot resources in `Snapshot.close()`. Callbacks run on a native
worker. Use finite deadlines so a cancelled copy can release the snapshot
when the current callback returns.

The SDK checks physical identity before and after the copy, the byte limit,
snapshot evidence, header and SHA-256. The result owns its bytes independently
of the snapshot and adaptor. Each `bytes()` call gives a read-only buffer
with an independent position. A live provider must prove snapshot consistency
for its transport and appliance. For sampled values, use [Read RRD history](#read-rrd-history).

## Page a captured inventory

Capture related REST collections with `inventorySnapshot`. Each collection has
its own row limit. All captures must agree on authority and verified hardware and
software identity. Duplicate object keys fail. Exact observation and link
lookups use captured evidence.

```java
// Read the virtual servers and the pools one time. Then go through the virtual servers, 100 at a
// time.
try (var snapshot = rest.inventorySnapshot(List.of(
        new InventoryRequest("site", "ltm/virtual", "Common", List.of("default-pool"), 100, 1_000),
        new InventoryRequest("site", "ltm/pool", "Common", List.of(), 100, 1_000))).join();
     var scan = snapshot.scan(new InventoryScan.Query("ltm/virtual")).join();
     var first = scan.page(100).join()) {
    first.rows().forEach(row -> System.out.println(row.key()));
    // The cursor is there only if there are more objects.
    if (first.next().isPresent()) {
        try (var next = scan.page(100, first.next().orElseThrow()).join()) {
            System.out.println(next.rows().size());
        }
    }
}
```

Import `InventoryScan` from the adaptor package. `InventoryScan.Query` can
select an exact partition and a set of fields. An empty field list projects
identity and provenance. An empty optional keeps all observed fields.

A scan can outlive its snapshot. The scan, each page and its cursor are local.
A cursor can resume only its original scan, even if another scan shares the
same revision. Cancelling a page leaves its input cursor usable. A page owns
the returned observations and closes its continuation when the page is closed.
Check source coverage separately from page exhaustion.

## Search a captured inventory

Use a typed `InventorySearch` to search the pinned revision without another
device request. Predicates can match names, field values and states, or IP
addresses in a written route domain.

```java
// Look for almost this name, and for this address in route domain 42.
var query = new InventorySearch(List.of(
    new InventorySearch.Name("checkot", 1),
    new InventorySearch.Address("192.0.2.1", Optional.of("destination"),
        new InventorySearch.ExactDomain(42))));
// Read the virtual servers one time. The search uses the snapshot.
try (var snapshot = rest.inventorySnapshot(List.of(
         new InventoryRequest("site", "ltm/virtual", "Common", List.of("destination"), 100, 1_000))).join();
     var matches = snapshot.search(query).join();
     var page = matches.page(50).join()) {
    page.rows().forEach(row -> System.out.println(row.key()));
}
```

Import `InventorySearch` from the adaptor package and `Optional` from
`java.util`. Read each continuation while its owning page is open. Search
exhaustion and collection coverage are separate results.

## Stream a verified encrypted UCS

Use `Device.downloadEncryptedUcs` with a reviewed `EncryptedUcsRequest`, a byte limit,
and an `OutputStream` opened on a private staging file. The request names the exact
physical REST member, its version and build, the UCS basename, expected length and
SHA-256 digest. The SDK streams bounded chunks, verifies the member and digest, and
flushes staging before returning an `EncryptedUcsReceipt`.

```java
var request = new EncryptedUcsRequest(member, software, basename, expectedBytes, sha256);
EncryptedUcsReceipt receipt;
try (var staging = Files.newOutputStream(privateStage)) {
    receipt = device.downloadEncryptedUcs(request, expectedBytes, staging, Duration.ofMinutes(2));
}
```

Publish the temporary file only after receipt and successful close. Discard it on failure.
For an asynchronous transfer, call `AsyncDevice.downloadEncryptedUcs` and await the
returned `UcsDownload.completion()` stage. `requestCancellation()` asks the native
transfer to stop. Wait for completion before closing or discarding staging, including
when a write or flush is already in progress. A staging `IOException` retains its
original cause through the JNI call.
