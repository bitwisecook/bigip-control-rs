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
