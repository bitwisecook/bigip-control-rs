# Get started with BIG-IP in Java

[Java API](../../../java-api/index.html) ·
[Shared workflow](../../../docs/guides/binding-workflows.md) ·
[Adaptor design](../../../docs/design/api/adapter.md)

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
  bindings/java/examples/adaptor/BigipRecoverReply.java \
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
