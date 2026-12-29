# Check, commit and revert a change in C

Use a native C transaction for a synchronous checked change. Inspect
each result code before using its output handle.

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

<!-- example-links: checked-change-c -->

```c
check(bigip_transaction_load(tx, NULL, &error), "load baseline", &error);
check(bigip_transaction_preview(tx, &preview, &error), "preview", &error);
require(bigip_preview_ready(preview), "ready preview", NULL);
```

## Verify the run and its inverse

Commit to obtain an owned outcome. Ask the transaction for its run
and read the run status. Pass the original outcome to
`bigip_outcome_revert()` to make the checked inverse. Free the outcome,
the run and the preview when their last use ends.

Check the ratio after commit. Verify that the inverse restores the first
ratio to 2 and leaves the other at 1. This example uses a journal in
memory and sends requests to a fixture. For connected work, keep a
persistent journal and scope the recovery to the same authority.
See [Errors and recovery](errors-and-recovery.md).

[Preview](../../../c-family-api/control_8h.html#af1acb2d4fe201165ffc98e1661d78bed) ·
[Commit](../../../c-family-api/control_8h.html#abe8b2a98ecab8e0021df60e9a59f2891) ·
[Outcome inverse](../../../c-family-api/control_8h.html#a8bb13c9419b5d4b728463acf3ac11722)

## Run the checked change

From the source root, set `BIGIP_SDK` to the SDK root. This is the Linux
compile command. See the [build guide](../../../docs/build-bindings.md)
for native dependencies.

```sh
cc -std=c11 -I"$BIGIP_SDK/include" bindings/c/examples/adaptor/checked_change.c \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o checked-change-c
./checked-change-c
```

Expected output

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

[Download the example](../examples/adaptor/checked_change.c)

<a id="complete-checked-change"></a>

<details>
<summary>Complete C example</summary>

<!-- example: source bindings/c/examples/adaptor/checked_change.c -->

</details>
