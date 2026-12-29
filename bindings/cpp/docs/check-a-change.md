# Check, commit and revert a change in C++

Use a native C++ transaction for a synchronous checked change. The
handles release their native resources at scope exit. Catch
`bigip::error` to inspect a structured failure.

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

<!-- example-links: checked-change-cpp -->

```cpp
tx.load();
const auto proposal = tx.preview();
check(proposal.ready() && proposal.changes().size() == 1, "one ready change");
```

## Verify the run and its inverse

Commit to obtain an outcome and its run. Use the run ID on the same
adaptor to read the recorded status. Call `revert()` on the original
outcome to make a checked inverse.

Check the ratio after commit. Verify that the inverse restores the first
ratio to 2 and leaves the other at 1. This example uses a journal in
memory and sends requests to a fixture. For connected work, keep a
persistent journal and scope the recovery to the same authority.
See [Errors and recovery](errors-and-recovery.md).

[Preview](../../../c-family-api/classbigip_1_1Transaction.html#a50829d9867292ad1e172c86f688e0273) ·
[Commit](../../../c-family-api/classbigip_1_1Transaction.html#a092bd6bca88658be90d212c16b8a16cd) ·
[Outcome inverse](../../../c-family-api/classbigip_1_1Outcome.html#aeec446eb7aa0ad9f60590db35a19c397)

## Run the checked change

From the source root, set `BIGIP_SDK` to the SDK root. This is the Linux
compile command. See the [build guide](../../../docs/build-bindings.md)
for native dependencies.

```sh
c++ -std=c++17 -I"$BIGIP_SDK/include" bindings/cpp/examples/adaptor/checked_change.cpp \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o checked-change-cpp
./checked-change-cpp
```

Expected output

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

[Download the example](../examples/adaptor/checked_change.cpp)

<a id="complete-checked-change"></a>

<details>
<summary>Complete C++ example</summary>

<!-- example: source bindings/cpp/examples/adaptor/checked_change.cpp -->

</details>
