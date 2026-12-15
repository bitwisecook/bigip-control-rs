# BIG-IP Java binding

[API and driver coverage](coverage.md)

[Manual index](../README.md) · [Source](../java/src/org/tcllsp/bigip/package-info.java)

Offline BIG-IP planning and profiler requests from Java. Compile with the JDK and put bigip-control-bridge on PATH. From the wrapper directory, generate the manual with JDK 21 or newer using `javadoc --snippet-path examples -d api java/src/org/tcllsp/bigip/*.java`.

```java
import org.tcllsp.bigip.Client;

public class Monitor {
    public static void main(String[] args) throws Exception {
        var client = new Client("bigip-control-bridge");
        System.out.println(client.invoke(
            "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}"));
    }
}
```

## API reference

- [Typed endpoints and runnable example](../../java-api/org/tcllsp/bigip/Endpoint.html#parse(java.lang.String))
- [Client](java/client.md)
- [Client constructor](java/client.md#client)
- [Client.invoke](java/client.md#invoke)

[Operations and error codes](protocol/README.md)
