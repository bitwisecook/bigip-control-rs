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
