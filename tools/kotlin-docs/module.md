# Module bigip-kotlin

Use the Kotlin adaptor to read a snapshot or make a checked change to one
device. Load, commit, run status and revert are suspending calls. Open the
adaptor, select the device, draft a change and inspect a preview synchronously.

## Getting started with Kotlin

The [Kotlin getting started guide](https://bitwisecook.github.io/bigip-control-rs/bindings/kotlin/docs/getting-started.html)
explains how to follow a saved HTTPS listener's TLS configuration and how to
commit and restore a pool-member change in a fixture. It includes the saved
listener's SCF, Kotlin source and a deployment plan across HA and DNS.

For coroutine cancellation and run recovery, see
[Errors and recovery](https://bitwisecook.github.io/bigip-control-rs/bindings/kotlin/docs/errors-and-recovery.html).
