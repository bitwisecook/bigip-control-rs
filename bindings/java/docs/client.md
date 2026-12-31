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
