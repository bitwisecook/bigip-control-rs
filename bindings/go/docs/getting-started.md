# Get started with BIG-IP in Go

[Go API](../../../go-api/index.html) ·
[Shared workflow](../../../docs/guides/binding-workflows.md) ·
[Adaptor design](../../../docs/design/api/adaptor.md)

Read a saved listener, check a pool change and rehearse a checkout release.
Set up [cgo and the matching static library](reference/adaptor/native.md#which-calls-need-the-package).
Use the native Go SDK for the estate rehearsal. The
[build and installation guide](../../../docs/build-bindings.md) describes the Go module.
Run the commands from the source checkout. They use local files and in-memory
fixtures without a BIG-IP address or credentials.

To run from the unpacked manual, set `BIGIP_GO_SDK` to the absolute path
of the extracted SDK module. That directory contains `go.mod` and the
native library under `adaptor/native`. Use the same commands below after
pointing the examples module at the SDK.

```sh
(cd bindings/go/examples &&
  go mod edit -replace="github.com/bitwisecook/bigip-control-rs/bindings/go=$BIGIP_GO_SDK")
```

## Read a saved listener and TLS association

Use the [archive example](../examples/adaptor/archive/main.go) with the
[saved SCF](../../../fixtures/archive-objects.scf). The adaptor loads the
listener and follows its default pool, members and monitor. Look for
`2001:db8::10%0.443` and `/Tenant/App/backend`. The observations describe
the saved configuration.

```sh
(cd bindings/go/examples &&
  go run ./adaptor/archive scf ../../../fixtures/archive-objects.scf)
```

<a id="saved-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An archive read returns a view. A separate draft and preview lead to checked execution.](../../../docs/guides/observation-flow.svg)

Use the [certificate path example](../examples/adaptor/certificate-path/main.go)
with the [synthetic UCS](../../../fixtures/tls-path/backup.ucs). Its
[saved configuration](../../../fixtures/tls-path/bigip.conf) shows
`/Shop/checkout` at `192.0.2.10:443` with client SSL profile `/Shop/shop-tls`.
The example follows the profile to its certificate and key. It checks the
association in the saved file without contacting a device.

```sh
(cd bindings/go/examples &&
  go run ./adaptor/certificate-path ../../../fixtures/tls-path/backup.ucs /Shop/checkout)
```

```text
certificate /Shop/shop.crt 4A0FC301
the pair matches
```

[Archive driver](../../../go-api/adaptor/native/ArchiveDriver.html) ·
[Device load](../../../go-api/adaptor/native/Device.html#Load) ·
[Observation](../../../docs/glossary.rst#term-Observation)

## Check a pool change and keep the run ID

The [checked pool example](../examples/adaptor/checked-change/main.go) loads
a baseline, previews a ratio change from 2 to 5, and verifies 5 after commit.
The inverse returns the ratio to 2 and leaves the neighbour at 1.
The I/O methods block the caller and take a context. The preview
uses evidence already loaded into the draft.

<a id="check-pool-preview"></a>

<!-- example-links: checked-change-go -->

```go
if err := tx.Load(ctx); err != nil {
    return err
}
preview, err := tx.Preview()
if err != nil {
    return err
}
```

```sh
(cd bindings/go/examples && go run ./adaptor/checked-change)
```

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

If a wait ends after admission, save the run ID. Use a fresh context and
reopen the same run with the original journal and authority. Read its status
before you advance or prepare an inverse. Close owned handles after their last
use. The [lost-reply example](errors-and-recovery.md#go-lost-commit-reply-fixture)
recovers the committed result after one native commit request.

[Transaction](../../../go-api/adaptor/native/Transaction.html) ·
[Run lookup](../../../go-api/adaptor/native/Adaptor.html#Run) ·
[Run status](../../../go-api/adaptor/native/Run.html#Status)

## Create, change and remove an HTTPS virtual server

The [complete HTTPS program](../examples/adaptor/https-listener/main.go) creates
a pool with one member, a client SSL profile and a virtual server. It uses
one transaction, so the device creates all the objects or none. The program
then reads the objects back, changes them, and removes them.

```sh
(cd bindings/go/examples && go run ./adaptor/https-listener)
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

## Rehearse checkout publication and rollback

Use the [Go estate example](../examples/estate/estate/main.go) with the
[shared rehearsal input](../../../fixtures/estate/checkout-rehearsal.json).
In `deploy` mode, the fixture records six writes and reports `complete`.
In `rollback` mode, it refuses the Wide IP write, restores the five earlier
writes in reverse order and reports `rolled_back` with no pending work.

```sh
(cd bindings/go/examples &&
  go run ./estate/estate deploy ../../../fixtures/estate/checkout-rehearsal.json &&
  go run ./estate/estate rollback ../../../fixtures/estate/checkout-rehearsal.json)
```

Use the [SCF-backed preview](estate-deployment.md#preview-with-real-observations)
to read the east authority from the supplied snapshot. That preview has
no DNS driver, so it blocks the publication.

<a id="checkout-release-flow"></a>

<!-- diagram: linked plan-flow -->

![The plan orders the changes. A connected executor needs current evidence and qualification for each participant.](../../../docs/guides/plan-flow.svg)

[Fixture backend](../../../go-api/estate/FixtureBackend.html) ·
[Connected preview](../../../go-api/adaptor/native/Drivers.html#PreviewEstate) ·
[Interactive checkout timeline](../../../docs/design/diagrams/checkout-timeline.html)

Use the [Go application plan](reference/application/plan.md#read-the-checkout-placement)
to trace the two-site canary's allocations to the listener keys, writers and
ordered estate steps.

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
  See [ConfigSync preview](../../../go-api/adaptor/native/Estate.html#PreviewConfigSync)
  and the [grouped design](../../../docs/design/checkout-workload.md#add-an-ha-pair).

## Stream a verified encrypted UCS

Use a `native.EncryptedUCSRequest` containing the reviewed physical member ID,
TMOS version and build, and the acknowledged archive basename, size and
SHA-256 digest. Pass a private staging `io.Writer` and an explicit byte ceiling.

```go
receipt, err := device.DownloadEncryptedUCS(ctx, request, maxBytes, staging)
if err != nil {
    return err
}
// Publish the private output after closing it successfully.
_ = receipt
```

A staging writer with `Flush() error` is flushed after verification.
Use the context to cancel between writes. Dispose of private staging on
failure and use the returned receipt to identify the verified bytes. See the
[Adaptor transfer contract](../../../docs/design/api/adaptor.md#stream-a-verified-encrypted-ucs).
