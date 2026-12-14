# BIG-IP Java binding

[API and driver coverage](coverage.md)

[Manual index](../README.md) · [Source](../java/src/org/tcllsp/bigip/package-info.java)

Offline BIG-IP planning and profiler requests from Java. Compile with the JDK and put bigip-control-bridge on PATH. Generate the manual with `javadoc -d api src/org/tcllsp/bigip/*.java`.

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

- [Client](java/client.md)
- [Client constructor](java/client.md#client)
- [Client.invoke](java/client.md#invoke)

[Operations and error codes](protocol/README.md)
