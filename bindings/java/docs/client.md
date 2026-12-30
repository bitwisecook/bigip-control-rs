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
