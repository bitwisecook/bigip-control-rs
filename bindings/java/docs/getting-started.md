# Get started with BIG-IP in Java

[Java API](../../../java-api/index.html) ·
[Shared workflow](../../../docs/guides/binding-workflows.md) ·
[Adaptor design](../../../docs/design/api/adaptor.md)

Read a saved listener, check a pool change and rehearse a checkout release.
Use Java 21 or newer and the [matching Java SDK](../../../docs/build-bindings.md).
The examples use local files and in-memory fixtures without a BIG-IP
address or credentials.

## Set the SDK location

Set `BIGIP_JAVA_JAR` to the SDK JAR and `BIGIP_JAVA_NATIVE` to the directory
that contains its native library. From the source checkout or unpacked manual,
compile the examples once. Define the helper below to run them.

```sh
mkdir -p example-classes
javac --release 21 -cp "$BIGIP_JAVA_JAR" -d example-classes \
  bindings/java/examples/BigipConnect.java \
  bindings/java/examples/adaptor/BigipArchive.java \
  bindings/java/examples/adaptor/BigipCertificatePath.java \
  bindings/java/examples/adaptor/BigipCheckedChange.java \
  bindings/java/examples/adaptor/BigipHttpsListener.java \
  bindings/java/examples/adaptor/BigipRecoverReply.java \
  bindings/java/examples/estate/BigipEstateReaders.java \
  bindings/java/examples/estate/BigipEstate.java

run_java() {
  java --enable-native-access=ALL-UNNAMED -Djava.library.path="$BIGIP_JAVA_NATIVE" \
    -cp "$BIGIP_JAVA_JAR:example-classes" "$@"
}
```

## Read a saved listener and TLS association

Use the [archive example](../examples/adaptor/BigipArchive.java) with the
[saved SCF](../../../fixtures/archive-objects.scf). The adaptor loads the
listener and follows its default pool, members and monitor. Look for
`2001:db8::10%0.443` and `/Tenant/App/backend`. The observations describe
the saved configuration.

```sh
run_java BigipArchive scf fixtures/archive-objects.scf
```

<a id="saved-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An archive read returns a view. A separate draft and preview lead to checked execution.](../../../docs/guides/observation-flow.svg)

Use the [certificate path example](../examples/adaptor/BigipCertificatePath.java)
with the [synthetic UCS](../../../fixtures/tls-path/backup.ucs). Its
[saved configuration](../../../fixtures/tls-path/bigip.conf) shows
`/Shop/checkout` at `192.0.2.10:443` with client SSL profile `/Shop/shop-tls`.
The example follows the profile to its certificate and key. This checks an
association in a saved file without contacting a device.

```sh
run_java BigipCertificatePath fixtures/tls-path/backup.ucs /Shop/checkout
```

```text
certificate /Shop/shop.crt 4A0FC301
the pair matches
```

[Archive driver](../../../java-api/io/github/bitwisecook/bigip/driver/ArchiveDriver.html) ·
[Device load](../../../java-api/io/github/bitwisecook/bigip/adaptor/Device.html#load(io.github.bitwisecook.bigip.adaptor.LoadOptions)) ·
[Observation](../../../docs/glossary.rst#term-Observation)

## Check a pool change and keep the run ID

The [checked pool example](../examples/adaptor/BigipCheckedChange.java) loads
a baseline, previews a ratio change from 2 to 5, and verifies 5 after commit.
The inverse returns the ratio to 2 and leaves the neighbour at 1.
The blocking API waits on the caller thread. See the
[async API](errors.md#handle-a-stopped-wait) for future cancellation and
run lookup. A preview uses evidence already loaded into the draft.
See [preview decisions](errors.md#inspect-a-preview-before-admission) for an
unread baseline and a typed blocker before admission.

<a id="check-pool-preview"></a>

<!-- example-links: java-getting-started-preview -->

```java
tx.load();
var proposal = tx.preview();
require(proposal.ready() && proposal.changes().size() == 1, "Expected one ready change");
```

```sh
run_java BigipCheckedChange
```

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

After an uncertain reply, keep the same run ID and journal. The
[lost-reply example](../examples/adaptor/BigipRecoverReply.java) reopens
that run and recovers the committed result.

```sh
run_java BigipRecoverReply
```

```text
Commit reply: maybe-delivered
Recovered: committed
Commit requests: 1
```

[Transaction](../../../java-api/io/github/bitwisecook/bigip/adaptor/Transaction.html) ·
[Run status](../../../java-api/io/github/bitwisecook/bigip/adaptor/Run.html#status()) ·
[Named-run recovery](errors.md#recover-after-a-lost-commit-reply)

## Create, change and remove an HTTPS virtual server

The [complete HTTPS program](../examples/adaptor/BigipHttpsListener.java) creates
a pool with one member, a client SSL profile and a virtual server. It uses
one transaction, so the device creates all the objects or none. The program
then reads the objects back, changes them, and removes them.

```sh
run_java BigipHttpsListener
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

## Compare a checkout manifest with saved configuration

Use the [Java estate reader](../examples/estate/BigipEstateReaders.java) to
compare the desired checkout manifest with the saved east configuration.
Supply the driver map to
[Estate.preview](../../../java-api/io/github/bitwisecook/bigip/adaptor/Estate.html#preview(java.nio.file.Path,java.util.Map)).
The reader uses the authority name from the manifest to select each source.

<a id="java-saved-estate-preview-diagram"></a>

![The east snapshot supplies the LTM observations. The missing DNS reader leaves publication blocked.](../examples/estate-readers.svg)

<a id="java-saved-estate-preview-example"></a>

<!-- example-links: java-saved-estate-preview -->

```java
var authority = args.length == 3 ? args[2] : "east";
var snapshot = new ArchiveDriver(Connection.file(Path.of(args[1]))).withFormat(ArchiveFormat.SCF);
var preview = Estate.preview(Path.of(args[0]), Map.of(authority, snapshot));
```

From the checkout or unpacked manual, extract the manifest with `jq` from the
[rehearsal input](../../../fixtures/estate/checkout-rehearsal.json). Supply
the [saved SCF](../../../fixtures/estate/checkout.scf) as the east reader.

```sh
jq '.manifest' fixtures/estate/checkout-rehearsal.json > checkout-manifest.json
run_java BigipEstateReaders checkout-manifest.json fixtures/estate/checkout.scf
```

The preview reports three `already_satisfied` LTM steps in the east archive
and three `blocked` DNS steps. Each DNS diagnostic says `no driver for this
authority`. The archive lacks current DNS evidence. For example, the reader
reports these lines:

```text
preview already_satisfied east /Common/checkout
preview blocked dns /Common/checkout.example.net
diagnostic dns /Common/checkout.example.net: no driver for this authority
```

Read
[steps](../../../java-api/io/github/bitwisecook/bigip/adaptor/Estate.DriverPreview.html#steps())
and [diagnostics](../../../java-api/io/github/bitwisecook/bigip/adaptor/Estate.DriverPreview.html#diagnostics())
together before choosing the next action.

Before a connected change, use the
[device onboarding gate](../../../docs/design/device-onboarding.md#check-the-local-configuration-gate)
to establish device identity and readiness. Verify current evidence and
qualification for each authority before you advance through the
[checkout preview and prepare stages](../../../docs/design/checkout-workload.md#preview-and-prepare).

[Shared preview-to-execution diagram](#checkout-release-flow) ·
[Preview](../../../docs/glossary.rst#term-Preview) ·
[Observation](../../../docs/glossary.rst#term-Observation)

## Rehearse checkout publication and rollback

Use the [estate example](../examples/estate/BigipEstate.java) with the shared
[rehearsal input](../../../fixtures/estate/checkout-rehearsal.json).
The preview lists six changes. The deployment applies them in order and
reports `mode complete`. The refusal case rejects the Wide IP change,
restores the five earlier writes in reverse order and reports
`mode rolled_back` with no pending work.

```sh
run_java BigipEstate --preview fixtures/estate/checkout-rehearsal.json
run_java BigipEstate fixtures/estate/checkout-rehearsal.json

jq '. + {reject: .manifest.publication}' fixtures/estate/checkout-rehearsal.json > checkout-refused.json
run_java BigipEstate checkout-refused.json
```

<a id="checkout-release-flow"></a>

<!-- diagram: linked plan-flow -->

![The plan orders the changes. A connected executor needs current evidence and qualification for each participant.](../../../docs/guides/plan-flow.svg)

[Estate rehearsal](../../../java-api/io/github/bitwisecook/bigip/adaptor/Estate.html#rehearse(java.nio.file.Path)) ·
[Interactive checkout timeline](../../../docs/design/diagrams/checkout-timeline.html)

## Evidence for connected use

- **HTTPS listener.** The archive exercises read a saved association. The pool
  fixture exercises a checked edit and inverse. A connected walkthrough must
  verify protected installation of the disposable pair, HTTPS, the update and
  ordered removal of unused assets. Capture the matching client reply,
  Configuration utility and exported SCF. See
  [file-object evidence](../../../docs/design/acceptance-evidence.md#milestone-3-breadth-of-operations).
- **Grouped LTM and BIG-IP DNS.** The rehearsal uses one LTM writer and one DNS
  writer. A connected run needs current ConfigSync, failover and DNS evidence
  for the intended topology. Assign one LTM writer, verify the revision of each
  peer and check the serving path before publication on the GTM writer.
  See the [grouped design](../../../docs/design/checkout-workload.md#add-an-ha-pair).

## Inspect configured TLS findings

Load the certificate file kind, both SSL profile kinds, their parents and any
referenced custom cipher groups and rules. The two projections use the loaded
view without sending requests. Readable entries retain their position in the
certificate file. An SCF can name a file while leaving those details unread.

```java
var certificates = view.certificateFindings();
var profiles = view.sslProfileFindings();
```

The result lists are immutable. An empty `Optional` for a profile's
post-quantum groups means unresolved. A present empty list means no group.

## Read configured certificate expiry

Load the certificate-file kind into a view and project its expiry without
making another request. The method is the same on views from a synchronous
or asynchronous load.

```java
var view = device.load(LoadOptions.kinds("sys/file/ssl-cert").whole(true).partial(true));
var inventory = view.certificateExpiryInventory();
for (var file : inventory.files()) {
    if (file.expiry() instanceof CertificateExpiryInventory.Expires expiry) {
        System.out.println(file.key().name() + " " + expiry.at().seconds());
    }
}
```

Check completeness before treating an empty inventory as absence. A kept
partial view retains a source refusal separately from each file's expiry.
Timestamps carry signed Unix seconds and a nanosecond offset. The projection
reports the configured file's expiry.

## Read an exact TCP connection

Use `TmshDriver.tcpConnection` with the reviewed `TcpEvidence.Identity` and
two literal `Endpoint` values containing explicit route domains and ports.
The asynchronous JNI call uses the retained protected management connection.

```java
var query = new TcpEvidence.Tuple(Endpoint.parse("192.0.2.1%0:51000"),
                                  Endpoint.parse("192.0.2.2%0:443"));
var scope = new TcpEvidence.LocalListener("/Common/web", "/Common/192.0.2.2");
var sample = tmsh.tcpConnection(query, enrolledMember, scope, providers, Duration.ofSeconds(5)).join();
if (sample.match() instanceof TcpEvidence.Unique row) {
    row.origin().ifPresent(System.out::println);
}
```

Use `Exact` for member and software checks. `Owned` and `FloatingListener`
also require the approved peer list and read ownership on both sides of the
lookup. Listener scopes verify the named virtual and virtual-address paths.
The future can cancel the native call. The exact `Instant` and match variant
remain available after the native sample is freed. Independently verify the
serving TLS selector when sharing a listener endpoint.

## Probe an application over HTTP

Use `HttpProbe.observe` with a resolved literal socket address and an HTTP
authority. The authority supplies the TLS verification name. HTTP/1.x also
accepts a separate Host override.

```java
import io.github.bitwisecook.bigip.transport.HttpProbe;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.time.Duration;

// Use the bytes of the address, so that Java does not ask DNS.
var endpoint = new InetSocketAddress(
    InetAddress.getByAddress(new byte[] {(byte) 192, 0, 2, 10}), 443);
// Send one request to this address, and make sure that the certificate has this name.
var evidence = HttpProbe.observe(new HttpProbe.Request(
    endpoint, "support-eu1", "checkout-v2", "checkout.example",
    "/health", null, HttpProbe.Protocol.HTTP_3, HttpProbe.Method.HEAD,
    new HttpProbe.Tls(null, null), Duration.ofSeconds(2)));
System.out.println(evidence.status() + " from " + evidence.peer());
```

TLS uses public Web PKI roots by default. Supply `CaCertificates` for
exclusive private roots and an optional exact leaf fingerprint. Response
statuses, timing, socket addresses and retained headers are returned in an
owned record. Native failures raise typed SDK exceptions. This synchronous
call returns after complete headers, and an HTTP/3 failure does not open a
TCP connection.

## Attribute a live TLS socket to a native listener

Use a protected tmsh driver, the reviewed member identity, and the full
names of the virtual server and virtual address. Choose local-only scope
or supply the reviewed traffic group and member set for floating ownership.
The SDK verifies the TLS peer, derives the exact TCP tuple from the open
socket and route domain, and requires one matching row while that socket
is still open. It returns a handshake, socket endpoints and the protected
TCP sample without sending an application request.

```java
var probe = new TcpEvidence.TlsProbe(
    endpoint, "app.example.com", TlsHandshake.Sni.NAMED,
    roots, Duration.ofSeconds(3), 7, leaf);
var observation = driver.observeTlsListener(
    probe, member, new TcpEvidence.LocalListener("/Common/app", "/Common/app-ip"),
    providers);
```

The method returns a cancellable `CompletableFuture<TcpEvidence.TlsListenerObservation>`.

## Probe a serving TLS listener

Use `TlsHandshake.probe` to collect the leaf actually served on a fresh connection.
Supply a resolved socket address, the DNS name the certificate must cover and
the trusted CA roots. Choose `Sni.OMIT` to check the default profile without
sending a server name.

```java
import io.github.bitwisecook.bigip.transport.CaCertificates;
import io.github.bitwisecook.bigip.transport.TlsHandshake;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.file.Path;
import java.time.Duration;

// Use the resolved address of the listener from your estate inventory.
var address = InetAddress.getByAddress(new byte[] {(byte) 192, 0, 2, 42});
var listener = new InetSocketAddress(address, 443);
var tls = TlsHandshake.probe(listener, "shop.example", TlsHandshake.Sni.NAMED,
    CaCertificates.ofFile(Path.of("site-ca.pem")), Duration.ofSeconds(3));
byte[] servingCertificate = tls.leafDer();
```

The check runs in process and sends no application data. It returns the verified
name, connection start time, serving leaf DER and trust-root-set fingerprint.
A shared listener address still requires independent physical member
attribution before you use that observation to verify a fleet rollout.

## Inspect a verified TLS connection

Use `TlsHandshake.inspect` when you need the exact socket tuple or must
perform a reviewed application check on the verified session.

```java
var inspected = TlsHandshake.inspect(listener, "shop.example", TlsHandshake.Sni.NAMED,
    CaCertificates.ofFile(Path.of("site-ca.pem")), Duration.ofSeconds(3), socket -> {
        var local = socket.local();
        var peer = socket.peer();
        // Use socket.remaining() to bound any independent device readback.
        return java.util.Map.entry(local, peer);
    });
var tuple = inspected.value();
byte[] servingCertificate = inspected.observation().leafDer();
```

The callback runs on the calling thread after trust verification. It can
use `read`, `write` and `flush` to exchange reviewed application data,
handling short writes explicitly. The borrowed connection closes before
`inspect` returns or propagates a callback exception. Keep the callback
within the original deadline. A successful result that arrives after the
deadline is withheld. The verified leaf and socket tuple can be retained
for comparison with independent, member-checked connection evidence.

## Collect a fleet TLS receipt

Use `TlsRollout.servingTrustRevision` to record the approved PEM roots.
Pass the reviewed rollout, path and resolved listener address to
`TlsRollout.observeServing`. The synchronous callback receives the borrowed
`TlsHandshake.Connection` and returns `TlsRollout.Attribution` from separate
appliance reads. Leave either optional field empty if the fact is unknown.
Bound the reads by the connection's remaining budget.

The owned `TlsRollout.Handshake` can be passed directly to `TlsRollout.verify`
along with an independent configuration inventory.

[Installed Java fixture](../test/transport/TlsServingTest.java)

## Verify a fleet TLS rollout

Use `TlsRollout.verify` with the approved request, observed configuration
inventory and independent handshakes. Each path identifies a physical member,
qualified listener and selection route. For a test without SNI, use
`TlsRollout.Profile.DEFAULT` with an empty server name. Still provide the
reviewed verification name for that path. Timestamps are whole, unsigned Unix
seconds as `BigInteger`.

```java
import io.github.bitwisecook.bigip.adaptor.TlsRollout;
import java.math.BigInteger;
import java.time.Instant;

var now = BigInteger.valueOf(Instant.now().getEpochSecond());
var report = TlsRollout.verify(request, inventory, proofs, now);
var heldPaths = report.selections().stream()
    .filter(selection -> selection.status() != TlsRollout.Status.VERIFIED)
    .toList();
```

Check `report.complete()` before completing the rollout. A matching configured
leaf can still produce `WRONG_SERVED_LEAF` when the listener serves a fallback.
Inspect `scopeHolds()` for fleet-wide reasons and `selections()` for evidence
status in approved path order. The verifier evaluates supplied evidence without
making device requests.
