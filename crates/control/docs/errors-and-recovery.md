# Handle BIG-IP errors in Rust

Choose [`blocking::Adaptor`](../../../rustdoc/bigip_control/blocking/struct.Adaptor.html)
for synchronous work. Use the async API with a supported runtime when the
caller needs to await I/O. Both use the same checked execution model. Inspect
[`Error`](../../../rustdoc/bigip_call/enum.Error.html) variants and their
structured `problem()` values.

[Execution sequence and state](../../../docs/design/execution-timelines.md) ·
[Error taxonomy](../../../docs/design/errors.md#one-taxonomy) ·
[Delivery](../../../docs/glossary.rst#term-Delivery) ·
[Journal](../../../docs/glossary.rst#term-Journal)

<a id="checked-run-context"></a>

<!-- diagram: linked execution-flow -->

![Host and journal authorise a scoped operation. Device evidence comes back to the caller.](../../../docs/guides/execution-flow.svg)

[Admission and commit](../../../docs/design/execution-timelines.md#admit-and-commit) ·
[Recovery and evidence](../../../docs/design/execution-timelines.md#recover-an-uncertain-result)

## Choose the next action

Handle a preview blocker before admission. For a stale refusal, read the
baseline again and review the new proposal. For a possible delivery without
a verified outcome, keep the same run identity and resolve its attempt.
For a partial stage, inspect each participant and the recorded decision.
Use the [shared delivery rules](../../../docs/design/errors.md#what-starts-a-second-try)
to interpret a transport result.

## Record stable diagnostics

Record the stable code, class, delivery and retry advice. Include the run or
stage ID when needed for recovery. Keep native request bodies, credentials
and secret values out of routine logs.

## Inspect or continue a run

Match `Error::Stale`, `Error::InDoubt` and `Error::Partial` explicitly. An
in-doubt error has a run reference. A partial error gives each participant's
outcome. Use `Transaction::run()` when a blocking call's wait ends after
admission. For async calls, use the
[`bigip_control::Adaptor`](../../../rustdoc/bigip_control/struct.Adaptor.html#method.run).
Await its I/O methods. Dropping the future does not cancel an admitted
run. Keep its ID so that another wait can continue it.

Reopen a blocking run with `Adaptor::run(id)`. Call `Run::status()` to read
the journal. Call `Run::outcome(&call)` to continue or obtain its outcome.
Use `Run::stop()` to request a safe stop. Use the committed outcome's
`revert(&call)` to request a checked inverse, then verify its result.

<a id="rust-read-run-status"></a>

```rust
let run = adaptor.run(run_id)?;
let status = run.status()?;
let outcome = run.outcome(&call)?;
```

[Blocking run](../../../rustdoc/bigip_control/blocking/struct.Run.html#method.status) ·
[Async calls](../../../docs/design/async-calls.md)

## Rehearse a refused promotion

The [complete Rust example](../examples/layers.rs) prepares a canary on
fixtures and rejects the later promotion on west. It verifies that east
returns to its canary state and that no restoration remains pending.

```sh
cargo run --locked -p bigip-control --example layers
```

Look for `west refused promotion; east canary restored`.

[Download the source](../examples/layers.rs)

<a id="complete-estate-example"></a>

<details>
<summary>Complete Rust example</summary>

<!-- example: source crates/control/examples/layers.rs -->

</details>
