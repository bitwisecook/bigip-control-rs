# Getting started with Swift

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

From the root of the source checkout, run:

```sh
cd bindings/swift/Examples/Consumer
swift run CertificatePath ../../../../fixtures/tls-path/backup.ucs /Shop/checkout
```

The [complete program](../Examples/Consumer/Sources/CertificatePath/main.swift) follows the profile's references and
checks the pair. The result describes the saved archive at the time of capture.

<a id="certificate-pair-check"></a>

<!-- example-links: swift-getting-started-certificate -->

```swift
let matches = try certificate.matches(key)
```

## Inspect configured TLS findings

Load the certificate file kind, both SSL profile kinds, their parents and any
referenced custom cipher groups and rules. The two projections use the loaded
view without sending requests. Readable entries retain their position in the
certificate file. An SCF can name a file while leaving those details unread.

```swift
let certificates = try view.certificateFindings()
let profiles = try view.sslProfileFindings()
```

The findings are owned Swift values. A nil `postQuantumGroups` means
unresolved. A known empty array means no group.

## Read configured certificate expiry

Load the certificate file kind with whole-inventory coverage when the account can
read every partition. Keep source refusals visible with `partial: true`.

```swift
let view = try await device.load(kinds: ["sys/file/ssl-cert"], whole: true, partial: true)
let inventory = try view.certificateExpiryInventory()
for file in inventory.files {
    if case let .expires(time) = file.expiry {
        print(file.key.name, time.seconds, time.nanoseconds)
    }
}
```

Check `inventory.complete` and `inventory.refusal` before using the result as a
complete list. Each file also records whether its expiry was available. The
projection uses the retained view and does no I/O. Use a fresh TLS connection
to check the certificate served by each listener.

## Verify a fleet TLS rollout

Use `TLSRollout.verify(_:inventory:handshakes:now:)` from `BigipAdaptor` to
compare the reviewed rollout with configured certificate inventory and
independent handshake receipts. Check `report.complete` and inspect
`scopeHolds` and each selection's status before completing the rollout.
The [Swift DocC manual](../../../swift-api/documentation/index.html) covers
the request and evidence types. The [fleet acceptance examples](../../../docs/design/agent-sdk-acceptance.md#reconcile-the-fleet-tls-rollout)
show why a listener can serve a fallback after the configuration shows the
replacement.

## Collect a fleet TLS receipt

In `BigipAdaptor`, use `TLSRollout.servingTrustRevision(caPEM:)` when recording
the approved CA roots. Await `TLSRollout.observeServing` with the reviewed
rollout, path and enrolled listener address. The closure receives a
`TLSHandshake.Connection` and returns a `TLSRollout.Attribution` with the
independently observed member and selector digest. Give the appliance reads
the remaining connection budget. Leave unproved fields nil.

Supply the returned `TLSRollout.Handshake` and an independent configuration
read to `TLSRollout.verify`.

[Swift DocC manual](../../../swift-api/documentation/index.html) ·
[Installed consumer](../Examples/Consumer/Sources/TLSServingProbe/main.swift)

## Commit and restore a pool member

<a id="checked-pool-diagram"></a>

<!-- diagram: linked execution-flow -->

![The SDK admits a checked run before a driver can send a change.](../../../docs/guides/execution-flow.svg)

[Run the complete pool example](core-workflow.md#run-the-fixture). The member's
ratio goes from 2 to 5 and back to 2. The other member stays at 1.

Use `await` to load and commit. Draft the edit and inspect the preview synchronously. A task can cancel its wait after the SDK admits the run. [Recover the admitted run](errors-and-recovery.md) if the wait ends early.

Live HTTPS setup also requires checked certificate and key installation and
removal. That lifecycle is outside the current Swift adaptor API.

## Create, change and remove an HTTPS virtual server

The [complete HTTPS program](../Examples/Consumer/Sources/HTTPSListener/main.swift) creates
a pool with one member, a client SSL profile and a virtual server. It uses
one transaction, so the device creates all the objects or none. The program
then reads the objects back, changes them, and removes them.

```sh
swift run --package-path bindings/swift/Examples/Consumer HTTPSListener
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

<a id="estate-plan-and-preview"></a>

## Plan and preview an estate

Use the [checkout placement](../../../docs/design/checkout-workload.md#estate-placement)
to map the workload to its LTM and DNS authorities. Create a
[release plan](../../../swift-api/documentation/bigipapplication/releaseplan/index.html)
synchronously from the release document. Await an
[estate preview](../../../swift-api/documentation/bigipestate/estate/index.html)
to compare the manifest with the drivers you give it.

Run the shared fixtures from the repository root after installing the native SDK library.

```bash
fixtures="$PWD/fixtures/estate"
swift run --package-path bindings/swift/Examples/Consumer EstatePlanning \
  "$fixtures/checkout-two-site-release.json" "$fixtures/checkout-rehearsal.json" "$fixtures/checkout.scf"
```

[Complete Swift source](../Examples/Consumer/Sources/EstatePlanning/main.swift).

The offline release plan has a canary stage and a promotion. The preview
uses the saved LTM configuration for the east authority. Three LTM objects
already match, and three DNS steps are blocked because the example gives no
DNS driver. Each failed read gives the object, class, delivery and reason.

The preview does not admit a run. Cancelling Swift's wait can leave reads
to finish. For grouped writes, peer convergence and DNS publication, follow
the [deployment rehearsal](../../../docs/guides/estate-deployment.md) in a
binding with an estate executor.

## Find workload associations

Use the connected estate and a suspending resolver to look up a workload's
objects or an object's workloads. Each source supplies its own revision,
matches and coverage. The SDK preserves partial coverage and ambiguous
matches in the typed result.

The [native estate reference](../../../swift-api/documentation/bigipestate/index.html)
describes the resolver contract and cancellation. The
[WorkloadLookup consumer](../Examples/Consumer/Sources/WorkloadLookup/main.swift)
exercises both directions. From the consumer package, run
`swift run WorkloadLookup` and expect `registry r7 /Tenant/checkout`.

<a id="checked-estate-stage"></a>

## Rehearse a checked estate stage

Use `BigipEstate.CheckedEstate` when a change has an unsubmitted draft for
each device. Open the adaptor with `Providers.journal(directory)` to retain
stage state after process exit. This example uses a temporary journal and
two in-memory LTM fixtures. It has no DNS switch or ConfigSync group.

```swift
let estate = try CheckedEstate(adaptor: adaptor)
let stage = try estate.stage(release: "checkout", name: "canary", authorities: ["east-a", "east-b"])
try stage.use(eastDraft)
try stage.use(westDraft)
let stageID = stage.id
let prepared = try await stage.prepare()
let ready = try await estate.status(stageID)
precondition(ready.state == "prepared" && !ready.decided)
```

Prepare can contact devices. Await `prepared.stop()` to abort before the
decision, or await `prepared.commit()` to record the decision and switch
the participants. Keep `stageID` if Swift cancels the wait or a reply goes
missing. With the previous coordinator stopped, reopen the same journal
and drivers. Read `estate.status(stageID)`, then await `estate.recover()`
to continue unfinished stages. Recovery can contact devices. The
[execution timeline](../../../docs/design/execution-timelines.md#admit-and-commit)
shows why a cancelled wait alone cannot settle the stage.

Run the complete fixture tests from a source checkout with its native library.

```bash
swift test --package-path bindings/swift --filter CheckedEstateTests
```

The stop case keeps both pool member ratios at 2. A successful switch raises
both ratios to 6. The lost-reply case reopens the journal and brings the second
ratio to 6 without committing the first switch again. Use the `BigipEstate`
[reference](../../../swift-api/documentation/bigipestate/checkedestate/index.html)
for the stage lifecycle and handle lifetime.

<a id="read-serving-cohorts"></a>

## Read serving cohorts and group evidence

Give `CheckedEstate` a `ServingPath` when a DNS wide IP selects between two
cohorts. Set the DNS management authority, both pool names and each cohort's
LTM listeners. The declaration keeps their names and does not contact the
devices. Use the same authorities as the [estate definition](../../../docs/design/estate-definition.md#map-dns-publication-to-the-ha-listener).
The [deployment sequence](../../../docs/guides/estate-deployment.md#guide-estate-deployment-flow-diagram)
shows where this read fits.

```swift
let estate = try CheckedEstate(adaptor: adaptor, servingPaths: [shop])
let stage = try estate.stage(release: "checkout", name: "review", authorities: writers)
let cohorts = try await stage.cohorts()
for observation in cohorts {
    print(observation.path, observation.live.pool, observation.idle.pool)
}
```

A cohort read gives the current DNS observation. The order of the declaration
does not select the live pool. Preparing and committing a stage have separate
checks and effects. The read does not push, save or switch anything.

When a stage manages a ConfigSync group, declare its one writer, prior revision
and management authority for each peer. Use independent evidence for the prior
revision and accept a possible receiving save only after approval. Await
`previewSyncGroups()` to inspect the peer evidence. Its native JSON is keyed by
writer. This declaration and preview do not submit the stage or send a push.

```swift
try stage.declareSyncGroup(writer: writer, baseline: reviewedBaseline,
                           trafficGroup: trafficGroup, acceptReceivingSave: receivingSaveApproved)
print(try await stage.previewSyncGroups())
```

```bash
swift test --package-path bindings/swift --filter ServingPathTests
```

The fixture reads a synthetic wide IP with blue live and green idle, with zero
writes. A second fixture checks the ConfigSync declaration and save-acceptance
guard without sending requests. It does not simulate peer convergence.

## Probe an application over HTTP

Await `HTTPProbe.observe` with a literal socket address and an HTTP authority
from `BigipTransport`. The authority supplies the TLS verification name.
HTTP/1.x also accepts a separate Host override.

```swift
import BigipTransport

if let endpoint = HTTPProbe.SocketAddress("192.0.2.10:443") {
    // Send one request to this address, and make sure that the certificate has this name.
    let evidence = try await HTTPProbe.observe(.init(
        endpoint: endpoint, authority: "checkout.example",
        vantage: "support-eu1", scopeRevision: "checkout-v2",
        resource: "/health", wireProtocol: .http3, timeout: .seconds(2)
    ))
    // Show the status, the address that answered, and the time to the headers.
    print(evidence.status, evidence.peer, evidence.headersElapsed)
}
```

TLS uses public Web PKI roots by default. Configure `.tls(caPEM:leafSHA256:)`
for exclusive private roots and an optional exact leaf fingerprint. Results
own their network addresses, timing and retained headers. Cancellation before
admission prevents dispatch. An admitted probe retains its deadline, and a
cancelled task receives no evidence.

Use `observeBlocking` when you own the blocking thread. The probe collects
only response headers, including redirect and error statuses, and HTTP/3
failure does not open a TCP connection.

## Attribute a live TLS socket to a native listener

Use a protected tmsh driver, the reviewed member identity, and the full
names of the virtual server and virtual address. Choose local-only scope
or supply the reviewed traffic group and member set for floating ownership.
The SDK verifies the TLS peer, derives the exact TCP tuple from the open
socket and route domain, and requires one matching row while that socket
is still open. It returns a handshake, socket endpoints and the protected
TCP sample without sending an application request.

```swift
let probe = TCPEvidence.TLSProbe(
    endpoint: endpoint, verificationName: "app.example.com", sni: .send,
    caPEM: roots, routeDomain: 7, timeout: .seconds(3), leafSHA256: leaf)
let observation = try await driver.observeTLSListener(
    probe, expected: member,
    scope: .localListener(virtualServer: "/Common/app", virtualAddress: "/Common/app-ip"),
    providers: providers)
```

## Probe a serving TLS listener

```swift
import BigipTransport
import Foundation

// Do a TLS handshake without a server name. The device then gives its default certificate.
let evidence = try await TLSHandshake.probe(
    endpoint,
    verificationName: "checkout.example",
    sni: .omit,
    caPEM: caPEM,
    timeout: .seconds(3)
)
```

Pass a literal socket address with port and explicit PEM roots as `Data`.
Use `.send` for named SNI and `.omit` for the default-profile path. Both verify
the DNS name. The observation owns the leaf DER, trust-root-set fingerprint,
and exact Unix connection start time.

The probe uses a native thread and sends no application data. A task cancelled
before dispatch makes no connection. Once started, the probe runs until it
completes or its deadline expires. Attribute the physical serving member
independently when the endpoint is shared.

[Serving evidence contract](../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Inspect a verified TLS connection

`TLSHandshake.inspect` lets you await a BIG-IP TCP lookup while the native
TLS socket that supplied the verified leaf is still open.

```swift
import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport

// Do a TLS handshake. The library calls the closure while the connection is open.
let inspection = try await TLSHandshake.inspect(
    endpoint, verificationName: "checkout.example", sni: .send, caPEM: caPEM, timeout: .seconds(5)
) { socket in
    // The connection table needs the route domain of each address.
    func withDomain(_ address: TLSHandshake.SocketAddress) throws -> Endpoint {
        let host = "\(address.ip)%\(routeDomain)"
        let literal = address.ip.contains(":") ? "[\(host)]:\(address.port)" : "\(host):\(address.port)"
        guard let endpoint = Endpoint(literal) else {
            throw BigipError.invalidArgument("the socket address could not be converted to a BIG-IP endpoint")
        }
        return endpoint
    }
    // Find the same connection on the device, in the time that is left.
    let tuple = try TCPEvidence.Tuple(client: withDomain(socket.local), listener: withDomain(socket.peer))
    let budget = try await socket.remaining()
    return try await driver.tcpConnection(tuple, expected: member, providers: providers, timeout: budget)
}
```

Supply the physical member identity and the configured BIG-IP route domain
independently. The client-side tuple must agree with the device's view. Check
`inspection.result.match` before attributing the flow. The returned handshake
owns the leaf, fingerprint and connection-start evidence.

The [native Swift inspection guide](../../../swift-api/documentation/bigiptransport/inspecttls/index.html)
describes socket I/O and cancellation.

[Serving evidence contract](../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)
