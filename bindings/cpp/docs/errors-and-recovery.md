# Handle BIG-IP errors in C++

Open a native adaptor with [`control.hpp`](../bigip/control.hpp).
The C++ API is synchronous. Use `bigip::error` to inspect structured
exception fields. `code_text()` returns the stable BIG-IP code. Native
handles use scope-based ownership.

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

Use the error's `kind()` to distinguish an uncertain or partial result,
and `class_name()` for the taxonomy. Inspect `outcomes()` for the
participants of a partial result. A bounded `Call` limits the wait.
Check `error.run_id()` or `Transaction::run()` after the wait ends.

Use `Adaptor::run(id)` to reopen with the original journal and authority.
Use `Run::status()` for a journal read and `Run::outcome()` to continue or
obtain the existing result. `Run::stop()` requests a safe stop.
`Outcome::revert()` requests a checked inverse of an applied change.

<a id="cpp-copy-run-identity"></a>

```cpp
std::optional<std::string> admitted;
try {
    transaction.commit(call);
} catch (const bigip::error &problem) {
    admitted = problem.run_id();
    throw;
}
```

[Structured error](../../../c-family-api/classbigip_1_1error.html) ·
[Run ID](../../../c-family-api/classbigip_1_1error.html#a2c9ecd2df144e7273aee66d4be80a24f) ·
[Journal status](../../../c-family-api/classbigip_1_1Run.html#aaf20394a98dbf711dd135b8435c274cd)

## Rehearse a refused publication

Install the C++ SDK. From the repository root, set `BIGIP_SDK` to the
directory that contains its `include` and `lib` directories. This is the
Linux compile command. See the [build guide](../../../docs/build-bindings.md)
for native dependencies.

```sh
c++ -std=c++17 -I"$BIGIP_SDK/include" bindings/cpp/examples/estate/estate.cpp \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o /tmp/bigip-cpp-estate
/tmp/bigip-cpp-estate fixtures/estate/checkout-rehearsal.json
```

The example prints `blockers 0` and `mode complete`. For a refusal, copy
the fixture and add a top-level `reject` equal to its
`manifest.publication` value. Run the same command with the copy.
Check for `mode rolled_back`, rejected publication, accepted restore
receipts and an empty pending list.

[Download the source](../examples/estate/estate.cpp) ·
[Download the fixture](../../../fixtures/estate/checkout-rehearsal.json)

<a id="complete-estate-example"></a>

<details>
<summary>Complete C++ example</summary>

<!-- example: source bindings/cpp/examples/estate/estate.cpp -->

</details>
