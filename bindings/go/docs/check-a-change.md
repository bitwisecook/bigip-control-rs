# Check, commit and revert a change in Go

Use a native Go transaction for a checked change. Its I/O methods
block the caller and take a context. Call `Close` on owned handles
when their last use ends.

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

<!-- example-links: checked-change-go -->

```go
if err := tx.Load(ctx); err != nil {
    return err
}
preview, err := tx.Preview()
if err != nil {
    return err
}
```

## Verify the run and its inverse

Check `preview.Ready()` before commit. Use `Transaction.Run()` to
obtain the admitted run. Read its status before obtaining the inverse
with `Outcome.Revert(ctx)`. A context deadline limits the wait.
An admitted run can continue after that deadline.

Check the ratio after commit. Verify that the inverse restores the first
ratio to 2 and leaves the other at 1. This example uses a journal in
memory and sends requests to a fixture. For connected work, keep a
persistent journal and scope the recovery to the same authority.
See [Errors and recovery](errors-and-recovery.md).

[Preview](../../../go-api/adaptor/native/Transaction.html#Preview) ·
[Commit](../../../go-api/adaptor/native/Transaction.html#Commit) ·
[Outcome inverse](../../../go-api/adaptor/native/Outcome.html#Revert)

## Run the checked change

Build the native library as described in the
[build guide](../../../docs/build-bindings.md). Run from the source root.

```sh
(cd bindings/go/examples && go run ./adaptor/checked-change)
```

Expected output

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

[Download the example](../examples/adaptor/checked-change/main.go)

<a id="complete-checked-change"></a>

<details>
<summary>Complete Go example</summary>

<!-- example: source bindings/go/examples/adaptor/checked-change/main.go -->

</details>
