# Read a BIG-IP snapshot in Rust

Use `blocking::Adaptor` for direct, synchronous calls. Use the async
`bigip_control::Adaptor` when the caller uses futures. Both forms return
a view. Field access has no new I/O.

[Adaptor architecture](../../../docs/design/api/adaptor.md) ·
[Object model](../../../docs/design/object-model.md#read-evidence-and-draft-changes) ·
[Observation](../../../docs/glossary.rst#term-Observation) ·
[View](../../../docs/glossary.rst#term-View)

<a id="observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An adaptor loads evidence into a view. A separate draft and preview lead to checked execution.](../../../docs/guides/observation-flow.svg)

[Read evidence](../../../docs/design/object-model.md#read-evidence-and-draft-changes) ·
[Draft a change](../../../docs/design/object-model.md#changes-to-objects) ·
[Inspect a preview](../../../docs/design/layers.md#see-the-preview)

## Read a listener and its pool

The sample uses a saved SCF as its source. Open an archive driver through
the adaptor. Load the virtual server and follow its default-pool link.
The load reads the source. Access to the returned view reads the saved
evidence in memory.

Use the observation to decide what to inspect next. To change
configuration, create a transaction against a writable authority. Use a
fresh load or checked preview when that change depends on current device
state. See [Errors and recovery](errors-and-recovery.md) for admission
and stale evidence.

<a id="load-the-linked-objects"></a>

```rust
let read = Read::kind("ltm/virtual")
    .follow("default-pool.monitor")
    .follow("rules");
let view = device.load(&call, read)?;
```

The async device uses `device.load(&call, read).await?`. The observation
in the example comes from this load. If the archive lacks a field, keep
that state distinct from a known empty value.

[Blocking load](../../../rustdoc/bigip_control/blocking/struct.Device.html#method.load) ·
[Async load](../../../rustdoc/bigip_control/struct.Device.html#method.load)

## Run the archive example

Run from the root of the source checkout.

```sh
cargo run --locked -p bigip-control --example archive_topology -- \
  scf fixtures/archive-objects.scf
```

Look for the default pool `/Tenant/App/backend` and the member address
`192.0.2.21` on port 8443. The sample reads the archive without a device.

[Download the example](../examples/archive_topology.rs) ·
[Download the SCF](../../../fixtures/archive-objects.scf)

<a id="complete-archive-example"></a>

<details>
<summary>Complete Rust example</summary>

<!-- example: source crates/control/examples/archive_topology.rs -->

</details>
