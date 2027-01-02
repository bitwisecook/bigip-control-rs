# Getting started with Kotlin

Use the adaptor to read a saved HTTPS listener, then commit and restore a
pool-member change on an in-memory device. Both exercises use fixtures.

[Manual](../README.md) · [Errors and recovery](errors-and-recovery.md) ·
[Glossary](../../../docs/glossary.rst)

## Follow the listener's TLS configuration

<a id="listener-observation-diagram"></a>

<!-- diagram: linked observation-flow -->

![An adaptor load returns a view with saved observations.](../../../docs/guides/observation-flow.svg)

The [SCF source](../../../fixtures/tls-path/bigip.conf) sets the client-side
profile of `/Shop/checkout` to `/Shop/shop-tls`. Its certificate chain refers
to `/Shop/shop.crt` and `/Shop/shop.key`.

<a id="listener-scf"></a>

```tcl
ltm virtual /Shop/checkout {
    destination /Shop/192.0.2.10:443
    ip-protocol tcp
    mask 255.255.255.255
    profiles {
        /Common/tcp { }
        /Shop/shop-tls {
            context clientside
        }
    }
    source 0.0.0.0/0
}
```

Use the dependencies in [Build and test](../README.md#build-and-test) to compile the example. Pass the UCS path and `/Shop/checkout` to its entry point.

The [complete program](../examples/adaptor/BigipCertificatePath.kt) follows the profile's references and
checks the pair. The result describes the saved archive at the time of capture.

<a id="certificate-pair-check"></a>

<!-- example-links: kotlin-getting-started-certificate -->

```kotlin
val matches = certificate.matches(key)
```

## Commit and restore a pool member

<a id="checked-pool-diagram"></a>

<!-- diagram: linked execution-flow -->

![The SDK admits a checked run before a driver can send a change.](../../../docs/guides/execution-flow.svg)

[Run the complete pool example](core-workflow.md#run-the-fixture). The member's
ratio goes from 2 to 5 and back to 2. The other member stays at 1.

Load and commit suspend. Draft the edit and inspect the preview synchronously. The example uses `runBlocking` at entry. Call suspending functions directly from a coroutine. [Recover the admitted run](errors-and-recovery.md) if the wait ends early.

Live HTTPS setup also requires checked certificate and key installation and
removal. That lifecycle is outside the current Kotlin adaptor API.

## Create, change and remove an HTTPS virtual server

The [complete HTTPS program](../examples/adaptor/BigipHttpsListener.kt) creates
a pool with one member, a client SSL profile and a virtual server. It uses
one transaction, so the device creates all the objects or none. The program
then reads the objects back, changes them, and removes them.

Set the variables as for the [pool example](core-workflow.md#run-the-fixture).

```sh
cp="$scratch/java:$scratch/kotlin:$stdlib:$coroutines"
kotlinc -jvm-target 21 -cp "$cp" -d "$scratch/https-example" \
  bindings/kotlin/examples/adaptor/BigipHttpsListener.kt
java --enable-native-access=ALL-UNNAMED -Djava.library.path="$scratch/jni" \
  -cp "$cp:$scratch/https-example" BigipHttpsListenerKt
```

```text
192.0.2.10:443 shop.example.test -> /Common/192.0.2.21:8080 ratio 1
192.0.2.10:443 store.example.test -> /Common/192.0.2.21:8080 ratio 3
After the removal: /Common/other
```

The first line is the result of the creation. The second line shows the new
site name and the new ratio. The last line has only the pool of another
application, which the program does not change.

The program uses a simulated device. The profile uses the certificate and
key of its parent profile. The program does not install a certificate or a
private key, and no client connects to the virtual server.

## Plan a deployment across HA and DNS

Use the [checkout placement](../../../docs/design/checkout-workload.md#estate-placement)
to map the workload to an LTM writer, its HA peer and a separate DNS authority.
Check serving readiness and peer convergence before DNS publication.
[Plan the release and preview the estate](application-and-estate.md) from
Kotlin. [Prepare checked stages](estate-stages.md) for direct device
participants. Use a binding with ConfigSync and DNS traffic stages for the
[HA and DNS rehearsal](../../../docs/guides/estate-deployment.md).

## Inspect configured TLS findings

Load the certificate file kind, both SSL profile kinds, their parents and any
referenced custom cipher groups and rules. The two projections use the loaded
view without sending requests. Readable entries retain their position in the
certificate file. An SCF can name a file while leaving those details unread.

```kotlin
import io.github.bitwisecook.bigip.kotlin.adaptor.certificateFindings
import io.github.bitwisecook.bigip.kotlin.adaptor.sslProfileFindings

val certificates = view.certificateFindings
val profiles = view.sslProfileFindings
```

The findings are owned Kotlin values. A null `postQuantumGroups` means
unresolved. A known empty list means no group.

## Read configured certificate expiry

Use the certificate-expiry extension on a view returned by a suspending load.
The property reads the view in memory.

```kotlin
import io.github.bitwisecook.bigip.adaptor.LoadOptions
import io.github.bitwisecook.bigip.kotlin.adaptor.CertificateExpiry
import io.github.bitwisecook.bigip.kotlin.adaptor.certificateExpiry

// Load the certificate files. A file that the library cannot read stays in the list.
val inventory = device.load(
    LoadOptions.kinds("sys/file/ssl-cert").whole(true).partial(true),
).certificateExpiry

for (file in inventory.files) {
    // Show the time at which each file expires, or the reason that there is no time.
    when (val expiry = file.expiry) {
        is CertificateExpiry.Expires -> println("${file.key.name()} ${expiry.at.seconds()}")
        is CertificateExpiry.Unavailable -> println("${file.key.name()} ${expiry.state}")
    }
}
```

The report keeps coverage and any source refusal separate from per-file expiry.
A complete empty inventory means the source found no certificate files in scope.
The result can outlive the adaptor.

## Read an exact TCP connection

The suspending `TmshDriver.tcpConnection` accepts an enrolled
`TcpEvidence.Identity` and both client-side endpoints. Each endpoint needs a
literal IP address, port and explicit route domain.

```kotlin
// Name the two ends of one connection. `%0` is the route domain.
val query = TcpEvidence.Tuple(Endpoint.parse("192.0.2.1%0:51000"),
                              Endpoint.parse("192.0.2.2%0:443"))
// Find it in the connection table, and only at this virtual server.
val sample = tmsh.tcpConnection(
    query, enrolledMember, timeout = 5.seconds,
    scope = TcpEvidence.Scope.LocalListener("/Common/web", "/Common/192.0.2.2"),
    providers = providers,
)
// The result has three forms: absent, one connection, or more than one.
when (val match = sample.match) {
    TcpEvidence.Match.Absent -> println("No matching connection")
    is TcpEvidence.Match.Unique -> println(match.origin)
    is TcpEvidence.Match.Ambiguous -> println(match.count)
}
```

`Scope.Owned` and `Scope.FloatingListener` use the complete approved peer set
and verify local ownership before and after the read. The local and floating
listener scopes also verify the named virtual and virtual-address paths.
Cancellation reaches the native call. The unique row keeps independently
nullable translated-source and origin endpoints, and the sample keeps exact
wall time. Independently verify the serving TLS selector when sharing a
listener endpoint.

## Probe an application over HTTP

In a coroutine, call `HttpProbe.observe` with a resolved literal socket
address and an HTTP authority. The authority supplies the TLS verification
name. HTTP/1.x also accepts a separate Host override.

```kotlin
import io.github.bitwisecook.bigip.kotlin.transport.HttpProbe
import java.net.InetAddress
import java.net.InetSocketAddress
import kotlin.time.Duration.Companion.seconds

// Use the bytes of the address, so that the program does not ask DNS.
val endpoint = InetSocketAddress(
    InetAddress.getByAddress(byteArrayOf(192.toByte(), 0, 2, 10)), 443)
// Send one request to this address, and make sure that the certificate has this name.
val evidence = HttpProbe.observe(HttpProbe.Request(
    endpoint = endpoint, authority = "checkout.example", resource = "/health",
    vantage = "support-eu1", scopeRevision = "checkout-v2",
    protocol = HttpProbe.Protocol.HTTP_3, timeout = 2.seconds,
))
println("${evidence.status} from ${evidence.peer}")
```

TLS uses public Web PKI roots by default. Use `HttpProbe.Tls` to configure
exclusive private roots or an exact leaf fingerprint. The result owns its
timing, socket addresses and headers. `observe` uses the I/O dispatcher.
Cancellation before dispatch prevents the connection. An in-flight probe
retains its native deadline and a cancelled coroutine receives no result.
Use `observeBlocking` when the caller owns the blocking thread. An HTTP/3
failure does not open a TCP connection.

## Attribute a live TLS socket to a native listener

Use a protected tmsh driver, the reviewed member identity, and the full
names of the virtual server and virtual address. Choose local-only scope
or supply the reviewed traffic group and member set for floating ownership.
The SDK verifies the TLS peer, derives the exact TCP tuple from the open
socket and route domain, and requires one matching row while that socket
is still open. It returns a handshake, socket endpoints and the protected
TCP sample without sending an application request.

```kotlin
val probe = TcpEvidence.TlsProbe(
    endpoint, "app.example.com", TlsHandshake.Sni.NAMED,
    roots, 3.seconds, 7u, leaf)
val observation = driver.observeTlsListener(
    probe, member, TcpEvidence.Scope.LocalListener("/Common/app", "/Common/app-ip"),
    providers)
```

Call the suspending method from a coroutine.

## Probe a serving TLS listener

Call `TlsHandshake.probe` from a coroutine to collect the leaf actually served
on a fresh connection. Supply a resolved address, the DNS name the certificate
must cover and your trusted CA roots. Choose `Sni.OMIT` to exercise the default
profile without sending SNI.

```kotlin
import io.github.bitwisecook.bigip.kotlin.transport.TlsHandshake
import io.github.bitwisecook.bigip.transport.CaCertificates
import java.net.InetAddress
import java.net.InetSocketAddress
import java.nio.file.Path
import kotlin.time.Duration.Companion.seconds

// Use the resolved address of the listener from your estate inventory.
val address = InetAddress.getByAddress(byteArrayOf(192.toByte(), 0, 2, 42))
val listener = InetSocketAddress(address, 443)
val tls = TlsHandshake.probe(
    endpoint = listener,
    verificationName = "shop.example",
    sni = TlsHandshake.Sni.NAMED,
    trustRoots = CaCertificates.ofFile(Path.of("site-ca.pem")),
    timeout = 3.seconds,
)
val servingCertificate = tls.leafDer
```

The check runs in process on the I/O dispatcher and sends no application data.
Cancelling before dispatch prevents the connection. Once started, the native
call may continue until its deadline. Record physical member attribution
separately before submitting evidence from a shared listener to the rollout
verifier.

## Inspect a verified TLS connection

Call `TlsHandshake.inspect` from a coroutine to obtain the exact socket tuple
or perform a reviewed application check on the verified session.

```kotlin
val inspected = TlsHandshake.inspect(
    listener, "shop.example", TlsHandshake.Sni.NAMED,
    CaCertificates.ofFile(Path.of("site-ca.pem")), 3.seconds,
) { socket ->
    // Use socket.remaining() to bound any independent device readback.
    socket.local to socket.peer
}
val tuple = inspected.value
val servingCertificate = inspected.observation.leafDer
```

The synchronous callback runs on one I/O thread after trust verification.
Use `inspectBlocking` to inspect on the calling thread, including within
another inspection. For reviewed application data, use `read`, `write`
and `flush` and handle short writes explicitly. Keep the borrowed
connection and its I/O on the callback thread. The socket closes on exit,
and a late callback result is withheld. Cancellation before dispatch skips
the connection. Once started, synchronous callback code must return before
closure. Retain the observation and socket tuple for comparison with
independent, member-checked connection evidence.

## Collect a fleet TLS receipt

Use `TlsRollout.servingTrustRevision` to record the approved PEM roots.
Await `TlsRollout.observeServing` with the rollout, path and resolved listener
address. The synchronous callback supplies `TlsRollout.Attribution` from
independent member and selector reads while the socket stays open. Use the
remaining connection budget and leave unknown fields null.
`observeServingBlocking` runs on the calling thread.

Pass the returned `TlsRollout.Handshake` and a separate configuration read
to `TlsRollout.verify`.

[Installed Kotlin fixture](../test/transport/TlsServingTest.kt)

## Verify a fleet TLS rollout

Use `TlsRollout.verify` with the approved request, observed configuration
inventory and independent handshakes. Each path names a physical member,
qualified listener and selection route. For a test without SNI, use
`TlsRollout.Selector.DefaultProfile` and omit `serverName`. Supply the reviewed
verification name for that path. Timestamps are whole Unix seconds as `ULong`.

```kotlin
import io.github.bitwisecook.bigip.kotlin.adaptor.TlsRollout

val report = TlsRollout.verify(request, inventory, proofs, nowUnixSeconds)
val heldPaths = report.selections.filter { it.status != TlsRollout.Status.VERIFIED }
```

Check `report.complete` before completing the rollout. A matching configured
leaf can still produce `WRONG_SERVED_LEAF` when the listener serves a fallback.
Inspect `scopeHolds` for fleet-wide reasons and `selections` for evidence status
in approved path order. Verification is synchronous and makes no device requests.
