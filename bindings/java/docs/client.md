# Client

[Java manual](index.md#api-reference) · [Binding layers](../../../docs/design/layers.md#bindings)

Use `Client` to run version 1 JSON requests that require no device. The client
loads the JNI library on its first call and runs each request in your JVM.
Use [the adaptor](index.md#open-the-front-door) for connected reads and changes.

## Constructor Details

### Client

Create the client with `new Client()`. The historical default name
`new Client("bigip-control-bridge")` remains a deprecated alias. The alias
throws `IllegalArgumentException` for a custom executable.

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
