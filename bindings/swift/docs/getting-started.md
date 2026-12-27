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

## Commit and restore a pool member

<a id="checked-pool-diagram"></a>

<!-- diagram: linked execution-flow -->

![The SDK admits a checked run before a driver can send a change.](../../../docs/guides/execution-flow.svg)

[Run the complete pool example](core-workflow.md#run-the-fixture). The member's
ratio goes from 2 to 5 and back to 2. The other member stays at 1.

Use `await` to load and commit. Draft the edit and inspect the preview synchronously. A task can cancel its wait after the SDK admits the run. [Recover the admitted run](errors-and-recovery.md) if the wait ends early.

Live HTTPS setup also requires checked certificate and key installation and
removal. That lifecycle is outside the current Swift adaptor API.

## Plan a deployment across HA and DNS

Use the [checkout placement](../../../docs/design/checkout-workload.md#estate-placement)
to map the workload to an LTM writer, its HA peer and a separate DNS authority.
Check serving readiness and peer convergence before DNS publication. The
Swift binding runs per-device operations. Use a binding with a grouped
estate executor for the [deployment rehearsal](../../../docs/guides/estate-deployment.md).
