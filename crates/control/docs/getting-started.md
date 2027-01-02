# Get started with BIG-IP in Rust

[Rust API](../../../rustdoc/bigip_control/index.html) ·
[Shared workflow](../../../docs/guides/binding-workflows.md) ·
[Adaptor design](../../../docs/design/api/adaptor.md)

Read a saved listener, check a pool change and rehearse a checkout release.
Run the examples from the source checkout. They use local files and in-memory
fixtures. They need no BIG-IP address or credentials.

## Read a saved listener and TLS association

Open the [saved SCF](../../../fixtures/archive-objects.scf) with the
[archive example](../examples/archive_topology.rs). It follows the listener
to its default pool, members and monitor. Look for `2001:db8::10%0.443`
and `/Tenant/App/backend`. These observations describe the saved file.

```sh
cargo run --locked -p bigip-control --example archive_topology -- \
  scf fixtures/archive-objects.scf
```

<a id="saved-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An archive read returns a view. A separate draft and preview lead to checked execution.](../../../docs/guides/observation-flow.svg)

Use the [certificate path example](../examples/certificate_path.rs) with the
[synthetic UCS](../../../fixtures/tls-path/backup.ucs). Its
[saved configuration](../../../fixtures/tls-path/bigip.conf) shows
`/Shop/checkout` at `192.0.2.10:443` with client SSL profile `/Shop/shop-tls`.
The example follows the profile to its certificate and key. It reports the
certificate serial `4A0FC301` and whether the pair matches. This checks an
association in a saved file without contacting a device.

```sh
cargo run --locked -p bigip-control --features model-ltm,model-sys --example certificate_path -- \
  fixtures/tls-path/backup.ucs /Shop/checkout
```

[Archive driver](../../../rustdoc/bigip_control/driver/archive/struct.ArchiveDriver.html) ·
[Device load](../../../rustdoc/bigip_control/blocking/struct.Device.html#method.load) ·
[Observation](../../../docs/glossary.rst#term-Observation)

## Check a pool change and keep the run ID

Use the [checked pool example](../examples/checked_change.rs) to load
a baseline, preview a ratio change from 2 to 5, and verify 5 after commit.
The inverse returns the ratio to 2 and leaves the neighbour at 1.
The blocking API makes both calls synchronously. An async transaction
awaits the baseline and outcome calls. It still previews synchronously.

<a id="check-pool-preview"></a>

<!-- example-links: checked-change-rust -->

```rust
tx.load(&call)?;
let preview = tx.preview();
assert!(preview.is_ready());
```

```sh
cargo run --locked -p bigip-control --example checked_change
```

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

After an uncertain reply, open the original run on the same journal before
you advance. A status reads the record. An outcome call can continue the run.
See the [error handling example](errors-and-recovery.md) and the
[shared lost-reply case](../../../docs/guides/binding-workflows.md#recover-after-a-lost-reply).

[Blocking transaction](../../../rustdoc/bigip_control/blocking/struct.Transaction.html) ·
[Async transaction](../../../rustdoc/bigip_control/struct.Transaction.html) ·
[Run status](../../../rustdoc/bigip_control/blocking/struct.Run.html#method.status)

## Create, change and remove an HTTPS virtual server

The [complete HTTPS program](../examples/https_listener.rs) creates
a pool with one member, a client SSL profile and a virtual server. It uses
one transaction, so the device creates all the objects or none. The program
then reads the objects back, changes them, and removes them.

```sh
cargo run --locked -p bigip-control --features model-ltm --example https_listener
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

From the source checkout, use the [Rust offline protocol example](../../../bindings/protocol/examples/requests.rs)
and `jq` with the shared [rehearsal input](../../../fixtures/estate/checkout-rehearsal.json).
This command exercises Rust's offline protocol rehearsal. Use the
[native Rust estate API](../../../rustdoc/bigip_control/estate/index.html)
for application code.

```sh
jq '{version: 1, operation: "estate_rehearse", input: .}' \
  fixtures/estate/checkout-rehearsal.json |
  cargo run --quiet --locked -p bigip-control-protocol --example requests -- /dev/stdin |
  jq -e '.result | select(.mode == "complete") | {mode, pending}'
```

Expect `"mode": "complete"` and `"pending": []`. The
[shared refusal command](../../../docs/guides/binding-workflows.md#rehearse-native-checkout-publication-refusal)
rejects the Wide IP change. It restores the five earlier writes and reports
`rolled_back` with no pending work.

<a id="checkout-release-flow"></a>

<!-- diagram: linked plan-flow -->

![The plan orders the changes. A connected executor needs current evidence and qualification for each participant.](../../../docs/guides/plan-flow.svg)

## Evidence for connected use

- **HTTPS listener.** The archive exercises read a saved association. The pool
  fixture exercises a checked edit and inverse. Use the
  [file-object evidence](../../../docs/design/acceptance-evidence.md#milestone-3-breadth-of-operations)
  to plan protected asset installation. A connected walkthrough must verify
  installation, HTTPS, the update and ordered removal of unused assets.
  Capture the matching client reply, Configuration utility and exported SCF.
- **Grouped LTM and BIG-IP DNS.** The rehearsal uses one LTM writer and one DNS
  writer. A connected HA run also needs a designated writer, checked prior
  revision, independent convergence evidence from each peer and proof that
  the correct member serves before GTM publication. The fixture has no
  ConfigSync, failover or DNS propagation. Follow the
  [grouped design](../../../docs/design/checkout-workload.md#add-an-ha-pair) and
  [interactive checkout timeline](../../../docs/design/diagrams/checkout-timeline.html).
