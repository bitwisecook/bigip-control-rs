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

## Page a captured inventory

Capture related REST collections with `inventorySnapshot`. Each collection has
its own row limit. All captures must agree on authority and verified hardware and
software identity. Duplicate object keys fail. Exact observation and link
lookups use captured evidence.

```java
try (var snapshot = rest.inventorySnapshot(List.of(
        new InventoryRequest("site", "ltm/virtual", "Common", List.of("default-pool"), 100, 1_000),
        new InventoryRequest("site", "ltm/pool", "Common", List.of(), 100, 1_000))).join();
     var scan = snapshot.scan(new InventoryScan.Query("ltm/virtual")).join();
     var first = scan.page(100).join()) {
    first.rows().forEach(row -> System.out.println(row.key()));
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
var query = new InventorySearch(List.of(
    new InventorySearch.Name("checkot", 1),
    new InventorySearch.Address("192.0.2.1", Optional.of("destination"),
        new InventorySearch.ExactDomain(42))));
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
