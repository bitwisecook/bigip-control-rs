# Getting started with Swift

Read a saved HTTPS listener, then commit and restore a pool-member change in a fixture.

## Read the listener

From the repository root, open the Swift consumer example package and run the
certificate example against the synthetic UCS archive.

```sh
cd bindings/swift/Examples/Consumer
swift run CertificatePath ../../../../fixtures/tls-path/backup.ucs /Shop/checkout
```

The example finds the client-side TLS profile on `/Shop/checkout`, then follows
its certificate and key references. These observations describe the archive
at the time of capture.

## Inspect configured TLS findings

Use a view that includes certificate files, client and server SSL profiles,
their parents and any custom cipher group rules. The projections own their
results and use only the loaded view.

```swift
let certificates = try view.certificateFindings()
let profiles = try view.sslProfileFindings()
```

A readable bundle contributes its certificate entries in file order. A profile
whose post-quantum groups could not be resolved has a nil list.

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

Use ``TLSRollout/verify(_:inventory:handshakes:now:)`` with the approved request,
observed configuration inventory and independent handshake receipts. Each path
names the physical member, qualified listener and selection route. For a test
of the listener without SNI, use `.defaultProfile` and omit `serverName`.
Supply the reviewed verification name even for that path. Timestamps are
whole Unix seconds as `UInt64`.

```swift
import BigipAdaptor

let report = try TLSRollout.verify(request, inventory: inventory, handshakes: proofs, now: nowUnixSeconds)
let heldPaths = report.selections.filter { $0.status != .verified }
```

Check `report.complete` before completing the rollout. A matching configured
leaf can still produce `.wrongServedLeaf` when the listener serves a fallback.
Inspect `scopeHolds` for fleet-wide reasons and `selections` for evidence status
in approved path order. The verifier uses the supplied evidence without I/O.

## Read an exact TCP connection

Import `BigipDriver` and `BigipTransport` with `BigipAdaptor`. Use a native
`TmshDriver` over the management connection to the physical member. Pass an
enrolled ``TCPEvidence/Identity`` and two literal endpoints with both ports and
explicit route domains.

```swift
// Name the two ends of one connection. `%0` is the route domain.
let query = TCPEvidence.Tuple(
    client: Endpoint("192.0.2.1%0:51000")!,
    listener: Endpoint("192.0.2.2%0:443")!)
// Find it in the connection table, and only at this virtual server.
let sample = try await tmsh.tcpConnection(
    query, expected: enrolledMember,
    scope: .localListener(virtualServer: "/Common/web", virtualAddress: "/Common/192.0.2.2"),
    providers: providers, timeout: .seconds(5))
// Show the pool member, if there is one such connection.
if case let .unique(row) = sample.match {
    print(row.origin as Any)
}
```

``TCPEvidence/Scope`` also supports an exact tuple by itself, the reviewed
floating traffic group, or the named floating listener. The floating modes
require the complete approved peer set and confirm local ownership before and
after the read. The match distinguishes absence, a unique row and ambiguity.
The sample keeps exact Unix seconds and nanoseconds. A failed binding or
ownership check throws a typed error and withholds the sample. Continue to
verify the serving TLS selector separately when listening virtuals share an
endpoint.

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

## Collect a fleet TLS receipt

Use ``TLSRollout/servingTrustRevision(caPEM:)`` to record the approved roots.
Await ``TLSRollout/observeServing(_:path:endpoint:caPEM:timeout:attribute:)``
with a reviewed serving path. The closure uses the still-open socket to
attribute the physical member and read the selection revision. Return these
values in ``TLSRollout/Attribution``, leaving unavailable values nil.
The collector binds the observed leaf, verified name, root-set fingerprint and
time into a ``TLSRollout/Handshake``. Configuration evidence remains a separate read.

## Run a checked change

From the same directory, run the pool example.

```sh
swift run Consumer
```

Use `await` to load, commit and revert. Draft an edit and inspect its preview
synchronously. The example commits a new pool-member ratio and restores the
original ratio with a checked inverse.

See the [listener SCF, workflow diagrams and full examples](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/getting-started.html)
and the [Swift error and recovery guide](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/errors-and-recovery.html).
For a multi-device deployment, start with <doc:Estate> and <doc:Workloads>.
