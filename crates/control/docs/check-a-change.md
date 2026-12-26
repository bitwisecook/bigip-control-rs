# Check, commit and revert a change in Rust

Use the blocking transaction when the caller uses synchronous Rust.
Use the async transaction for a caller that awaits I/O. Both forms
submit checked changes through the adaptor.

[Planning](../../../docs/design/planning.md) ·
[Execution sequence](../../../docs/design/execution-timelines.md) ·
[Baseline](../../../docs/glossary.rst#term-Baseline) ·
[Preview](../../../docs/glossary.rst#term-Preview) ·
[Run](../../../docs/glossary.rst#term-Run)

<a id="change-flow"></a>

<!-- diagram: linked plan-flow -->

![An intent and baseline produce a preview. Qualification and admission precede execution.](../../../docs/guides/plan-flow.svg)

[Plan construction](../../../docs/design/planning.md#how-the-planner-compiles-a-plan) ·
[Admission and evidence](../../../docs/design/execution-timelines.md#admit-and-commit)

## Load and review the change

The fixture starts with two pool members at ratios 2 and 1. Draft a
change to set the first ratio to 5. Load the baseline that the draft
requires. Review the intended member, new ratio and any blocker in the
preview. This preview has no admitted run. It leaves both ratios alone.

<a id="inspect-the-preview"></a>

<!-- example-links: checked-change-rust -->

```rust
tx.load(&call)?;
let proposal = tx.preview();
assert!(proposal.is_ready());
assert!(tx.run().is_none());
```

## Verify the run and its inverse

Await `load` and `commit` on the async transaction. Both commit forms
return a `blocking::CommitOutcome`. Its `revert(&call)` is synchronous.
Run that inverse on a blocking worker when the async executor needs
to stay responsive. Reopen the run on the same adaptor to read its
status. The inverse creates a separate transaction.

Check the ratio after commit. Verify that the inverse restores the first
ratio to 2 and leaves the other at 1. This example uses a journal in
memory and sends requests to a fixture. For connected work, keep a
persistent journal and scope the recovery to the same authority.
See [Errors and recovery](errors-and-recovery.md).

[Blocking preview](../../../rustdoc/bigip_control/blocking/struct.Transaction.html#method.preview) ·
[Async commit](../../../rustdoc/bigip_control/struct.Transaction.html#method.commit) ·
[Outcome inverse](../../../rustdoc/bigip_control/blocking/struct.CommitOutcome.html#method.revert)

## Run the checked change

Run from the root of the source checkout.

```sh
cargo run --locked -p bigip-control --example checked_change
```

Expected output

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

[Download the example](../examples/checked_change.rs)

<a id="complete-checked-change"></a>

<details>
<summary>Complete Rust example</summary>

<!-- example: source crates/control/examples/checked_change.rs -->

</details>
