# Getting Started with Swift and Kotlin

The adaptor binds a driver to a named management authority. Use it to load
a saved configuration or to prepare a checked change. Both examples below
use fixtures. They need no BIG-IP connection or credentials.

[Swift manual](../../bindings/swift/README.md) ·
[Kotlin manual](../../bindings/kotlin/README.md) ·
[Glossary](../glossary.rst)

## Follow the listener's TLS configuration

<a id="swift-kotlin-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An adaptor load returns a view and observations. A value or link in that view uses the saved evidence.](observation-flow.svg)

Use the synthetic UCS from the manual's fixture directory. Its
[SCF source](../../fixtures/tls-path/bigip.conf) has a virtual server
`/Shop/checkout` with `/Shop/shop-tls` on its client side. The profile
contains an entry that refers to `/Shop/shop.crt` and `/Shop/shop.key`.
Follow the entry to check the saved certificate and key match.

<a id="swift-kotlin-listener-scf"></a>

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

- Swift. [Run CertificatePath](../../bindings/swift/README.md#use) from the
  Consumer example package with the UCS and virtual-server path.
  [Full source](../../bindings/swift/Examples/Consumer/Sources/CertificatePath/main.swift).
- Kotlin. Build against the installed package as described in
  [Build and test](../../bindings/kotlin/README.md#build-and-test).
  [Full source](../../bindings/kotlin/examples/adaptor/BigipCertificatePath.kt)
  takes the same UCS and virtual-server arguments.

The certificate examples call the same check through each binding.

<a id="swift-kotlin-pair-check"></a>

<!-- example-links: swift-getting-started-certificate -->

```swift
let matches = try certificate.matches(key)
```

<!-- example-links: kotlin-getting-started-certificate -->

```kotlin
val matches = certificate.matches(key)
```

The archive holds configuration and file evidence. A value from this view
does not refresh. A matching pair does not show that a running device
serves that certificate.

## Commit and restore a pool member

<a id="swift-kotlin-execution-flow"></a>

<!-- diagram: linked execution-flow -->

![A draft and baseline produce a preview. Admission records the run before the driver can send a change.](execution-flow.svg)

Run the checked pool exercise for your language. It reads a ratio of 2,
commits a ratio of 5 and applies a checked inverse. The other member stays
at ratio 1.

- [Swift commands and complete program](../../bindings/swift/docs/core-workflow.md#run-the-fixture)
- [Kotlin commands and complete program](../../bindings/kotlin/docs/core-workflow.md#run-the-fixture)

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

In Swift, use `await` for load, commit, run status and revert. In Kotlin,
these methods suspend. The sample uses `runBlocking` at its program entry
point. From a coroutine, call the suspending methods directly.

In both languages, edits, preview and access to a transaction's run handle
are synchronous. Commit admits a run, and its state can advance during the
wait. Swift task cancellation can end that wait with `CancellationError`.
In Kotlin, coroutine cancellation can end the suspension, including a
`TimeoutCancellationException` from a bounded wait. After admission, use an
active task or coroutine to reopen the same run by its recorded run ID.

[Cancel a Swift wait](../../bindings/swift/docs/errors-and-recovery.md#cancel-the-wait-after-admission) ·
[Time out a Kotlin wait](../../bindings/kotlin/docs/errors-and-recovery.md#time-out-the-wait-after-admission) ·
[Call and cancellation design](../design/async-calls.md)

A connected HTTPS setup also needs protected certificate and key
installation, profile attachment, listener and pool readback, client
verification and checked cleanup. These examples verify saved references
and a pool change. The installed Swift and Kotlin adaptor APIs do not
provide the checked file-object operations needed for the full TLS asset
lifecycle in this walkthrough.

## Plan a deployment across HA and DNS

<a id="swift-kotlin-estate-flow"></a>

<!-- diagram: linked plan-flow -->

![The estate and workload feed a plan with participant stages and gates.](plan-flow.svg)

Use the [checkout topology and placement example](../design/checkout-workload.md#estate-placement)
to map the workload to an LTM writer, its receiver and the independent DNS
authority. Before DNS publication, require verified serving readiness and
peer convergence. Retain the same run identities during recovery.

The Swift package and the Kotlin facade currently expose single-authority
operations. A connected HA and DNS walkthrough needs a reviewed binding
that exposes the grouped estate operations. A single-device declaration
does not establish peer state or the order of DNS publication.
