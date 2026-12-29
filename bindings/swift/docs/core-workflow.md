# Read and change pool members in Swift

Open an `Adaptor` for one or more authorities. Calls that do I/O use
`async throws`. Use `await` to open the adaptor, load an object, load a
transaction baseline, commit or revert. Get a device handle, inspect a
view, draft an edit and read its preview without `await`.

[Adaptor design](../../../docs/design/api/adaptor.md) ·
[Observation](../../../docs/glossary.rst#term-Observation) ·
[View](../../../docs/glossary.rst#term-View) ·
[Run](../../../docs/glossary.rst#term-Run)

<a id="core-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An adaptor loads evidence into a view. A separate draft and preview lead to checked execution.](../../../docs/guides/observation-flow.svg)

[Read evidence](../../../docs/design/object-model.md#read-evidence-and-draft-changes) ·
[Checked execution](../../../docs/design/execution-timelines.md#admit-and-commit)

## Read a pool member

The example creates an in-memory pool with two members at ratios 2 and 1.
Read the first member into a view. The view keeps that snapshot while the
transaction changes the fixture. The example verifies this by reading the
old member again after commit.

<a id="read-pool-ratio"></a>

```swift
let view = try await device.load(Ltm.Pool.named(poolName))
let pool = try view.object(Ltm.Pool.self, named: poolName)
let before = try pool.members[first]?.ratio
```

## Load and review a change

Draft the change to ratio 5. The draft does not write to the device.

<a id="preview-pool-ratio"></a>

<!-- example-links: swift-pool-preview -->

```swift
try await tx.load()
let proposal = try tx.preview()
precondition(proposal.isReady && proposal.changes.count == 1 && tx.run == nil)
```

Load the [baseline](../../../docs/glossary.rst#term-Baseline) before you
inspect the [preview](../../../docs/glossary.rst#term-Preview).
The example requires one ready change and no admitted run. It then
commits, verifies ratio 5 and reads the committed status from the run.
The checked inverse returns the ratio to 2. The neighbour stays at 1.
See [Errors and recovery](errors-and-recovery.md) for stale and uncertain
results.

[Open the adaptor](../../../swift-api/documentation/bigipadaptor/adaptor/open%28_%3Aproviders%3A%29/index.html) ·
[Load a view](../../../swift-api/documentation/bigipadaptor/device/load%28kinds%3Akeys%3Afollow%3Awhole%3Apartial%3A%29/index.html) ·
[Read a preview](../../../swift-api/documentation/bigipadaptor/transaction/preview%28%29/index.html)

## Run the fixture

Set up the [Swift package](../README.md#build). From the repository root,
run the `Consumer` executable. It uses no appliance or credential provider.

```sh
(cd bindings/swift/Examples/Consumer && swift run Consumer)
```

Expected output

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

[Download the complete example](../Examples/Consumer/Sources/Consumer/main.swift)

<a id="complete-pool-fixture"></a>

<details>
<summary>Complete Swift example</summary>

<!-- example: source bindings/swift/Examples/Consumer/Sources/Consumer/main.swift -->

</details>

## Project a running REST collection

Import `BigipAdaptor` for the typed inventory extension on `RestDriver`.

```swift
let inventory = try await driver.inventory(
    InventoryRequest(
        authority: "site", kind: "ltm/monitor/http", partition: "Common",
        fields: ["interval"], pageSize: 100, maxRows: 1000),
    providers: providers)
```

The result owns its observations and records the physical member, software
version, build and capture time. Use the projection for discovery and obtain
fresh adaptor evidence for checked changes.
