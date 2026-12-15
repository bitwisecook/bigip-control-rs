# BIG-IP Java binding

[Read-only archive drivers](../../../reference/java/archive/index.html)

[Browse tmsh commands and topics](../../../reference/java/tmsh/index.html).

[API and driver coverage](../../coverage.md)

[Manual index](../../README.md) · [Source](../src/io/github/bitwisecook/bigip/package-info.java)

Offline BIG-IP planning and profiler requests from Java. Compile with the JDK and put bigip-control-bridge on PATH. From the wrapper directory, generate the manual with JDK 21 or newer using `javadoc --snippet-path examples -d api java/src/io/github/bitwisecook/bigip/*.java`.

```java
import io.github.bitwisecook.bigip.Client;

public class Monitor {
    public static void main(String[] args) throws Exception {
        var client = new Client("bigip-control-bridge");
        System.out.println(client.invoke(
            "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}"));
    }
}
```

## API reference

- [Typed endpoints and runnable example](../../../java-api/io/github/bitwisecook/bigip/Endpoint.html#parse(java.lang.String))
- [Client](client.md)
- [Client constructor](client.md#client)
- [Client.invoke](client.md#invoke)

[Operations and error codes](../../protocol/docs/README.md)

## Read a topology snapshot

Open an SCF, UCS or QKView with `Archive.open` in a try-with-resources
statement. The native library indexes the snapshot and returns Java
strings, unsigned numbers, lists and named fields. Observations retain
their values when the archive closes.

The [Java archive reference](../../../java-api/io/github/bitwisecook/bigip/Archive.html)
includes the complete example and its SDK command.

## Read managed objects over SSH

The native `ReadSession.openSsh` binds a read-only tmsh session. Use
`observe` to read confirmed fields, check availability and retain the
revision. The [Java SSH reference](../../../java-api/io/github/bitwisecook/bigip/ReadSession.html#openSsh(java.lang.String,java.lang.String,java.lang.String,java.nio.file.Path,int))
includes a complete program that reads a virtual server and follows its
iRules, pool members and TCP monitors.

## Inspect iControl REST routes

Use `ReadSession.openRest` and `inspect` with GET, HEAD or OPTIONS.
The Java response owns its HTTP status, repeated header entries and bytes.
The [Java REST reference](../../../java-api/io/github/bitwisecook/bigip/ReadSession.html#openRest(java.lang.String,java.lang.String,java.lang.String,int))
includes a runnable example for a virtual-server collection and instance.

## Preview a REST request target

Use `ReadSession.restRequestTarget` with unescaped path components and a
query map. The [Java route preview reference](../../../java-api/io/github/bitwisecook/bigip/ReadSession.html#restRequestTarget(java.lang.String,java.util.List,java.util.Map))
includes a runnable example that requires no appliance connection.

## Decode a saved timing response

Put the jar on the class path and its JNI library on `java.library.path`.
Pass the qualified rule path and saved stats file to the example. Java
uses `Optional<BigInteger>` for event counters, with an empty value for
each missing counter.

<!-- example: source bindings/java/examples/BigipRuleTiming.java -->

## Sample timing from a connected rule

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put the SDK jar on
the class path and its JNI library on `java.library.path`. Pass the qualified
path of a rule with timing enabled. The result holds the verified device and
counters after the session closes.

<!-- example: source bindings/java/examples/BigipSampleTiming.java -->

[Java sampling reference](../../../java-api/io/github/bitwisecook/bigip/ReadSession.html#sampleRuleTiming(java.lang.String))

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put the SDK jar on
the class path and its JNI library on `java.library.path`. Pass the listener
port to the example. The result uses `InetAddress` for addresses and
`BigInteger` for full-width unsigned counters.

<!-- example: source bindings/java/examples/BigipSampleConnections.java -->

[Java sampling reference](../../../java-api/io/github/bitwisecook/bigip/ReadSession.html#sampleConnections(int))

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. With the JAR and
native library in `packages`, pass the qualified pool path to the script.

```sh
java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
  -cp packages/bigip-control-0.1.0.jar BigipPoolMembers.java /Tenant/Apps/backend
```

`ReadSession.poolMembers` returns a list of members. Each has a name and an
optional endpoint backed by an `InetAddress` for IP literals. An empty list
means the driver verified the pool has no members.

Pass `--with-monitor` to use `ReadSession.poolConfiguration` and read the members,
monitor policy and revision together. If the pool changes during paging,
the configuration is unavailable.

<!-- example: source bindings/java/examples/BigipPoolMembers.java -->

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/ReadSession.html#poolMembers(java.lang.String))

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Run the example
to read the configured interval, timeout and revision together. Both
durations are exact unsigned values in seconds.

```sh
java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages -cp packages/bigip-control-0.1.0.jar BigipMonitorTiming.java /Common/tcp-check
```

<!-- example: source bindings/java/examples/BigipMonitorTiming.java -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the extracted
SDK, save and run the complete example below.

```sh
java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages -cp packages/bigip-control-0.1.0.jar BigipVirtualConfiguration.java /Common/frontend
```

The observation contains a typed listener, optional pool path and ordered
iRule paths at one revision. The REST driver requires all three fields.

Append `--tmsh` to read through tmsh over the same HTTPS connection.

<!-- example: source bindings/java/examples/BigipVirtualConfiguration.java -->

## Rehearse an estate transaction

![Java applies LTM changes and compensates them when DNS publication is refused.](../examples/estate.svg)

Extract the Java SDK. The [native estate reference](../../../java-api/io/github/bitwisecook/bigip/Estate.html#rehearse(java.nio.file.Path))
shows how to run this program against the checkout estate fixture. Use
`--preview` to list the proposed actions and their prerequisites. A rehearsal
prints preflight blockers, write receipts and any compensation still pending.

<!-- example: source bindings/java/examples/BigipEstate.java -->

## Plan a two-site canary

![Java plans an east canary before promotion at both sites.](../examples/canary.svg)

Extract the Java SDK. The [native application reference](../../../java-api/io/github/bitwisecook/bigip/Application.html#plan(java.nio.file.Path))
shows how to run this program against the checkout release fixture. The
plan contains immutable Java records for stages, object identities,
prerequisites and traffic weights.

<!-- example: source bindings/java/examples/BigipRollout.java -->

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../../../reference/java/rest/index.html)
for build instructions and the exact command for each route. Set
`BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.

```sh
java --enable-native-access=ALL-UNNAMED -Djava.library.path=target/inspect-java/jni -cp target/inspect-java/classes bindings/java/examples/BigipInspectRest.java GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

Append query arguments as `NAME=VALUE` pairs after `--`. The program
prints native HTTP status, repeated headers and exact response bytes.

<!-- example: source bindings/java/examples/BigipInspectRest.java -->
