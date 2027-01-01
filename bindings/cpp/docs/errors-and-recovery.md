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
participants of a partial result.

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

## Continue after a caller wait ends

A bounded [`Call`](../../../c-family-api/classbigip_1_1Call.html#a8082e43ef254a6bbe5204da4112c640e)
starts its budget at construction. [`Call::cancel()`](../../../c-family-api/classbigip_1_1Call.html#a72d18767afb8b4aadcc3ec7074ea2b3d)
can end its waits from another thread. Catch
[`bigip::cancelled_error`](../../../c-family-api/classbigip_1_1cancelled__error.html)
for cancellation, including its
[`timeout_error`](../../../c-family-api/classbigip_1_1timeout__error.html)
subtype. The stable codes are `bigip.wait.cancelled` and `bigip.wait.timeout`.

If cancellation ends the request before admission, the core sends no native
write and records no run. After admission, the run can continue. Retain the
transaction and check [`Transaction::run()`](../../../c-family-api/classbigip_1_1Transaction.html#afc4bb742bc333d530a3d4dbadc125fbd)
for its original owned handle. If the error carries a run ID, copy it for
later lookup with `Adaptor::run()`. While admission is settling, keep the
original transaction and request identity even if the handle is still empty.

The next wait uses a fresh `Call`. This example continues an available
original run or reopens it by the ID from the cancellation error. When both
are unavailable, it propagates the cancellation to the caller.

<a id="cpp-wait-again-for-the-original-run"></a>

```cpp
bigip::Outcome commit_or_continue(bigip::Transaction &tx, const bigip::Adaptor &adaptor) {
    try {
        // Wait for a maximum of 300 milliseconds.
        return tx.commit(bigip::Call{std::chrono::milliseconds{300}});
    } catch (const bigip::cancelled_error &problem) {
        // The wait stopped, but the run continues. Wait for the same run with a new time limit.
        const bigip::Call fresh{std::chrono::seconds{10}};
        if (auto run = tx.run()) return run->outcome(fresh);
        if (const auto id = problem.run_id()) return adaptor.run(*id, fresh).outcome(fresh);
        throw;
    }
}
```

To obtain the run before starting the outcome budget, call
[`Transaction::submit()`](../../../c-family-api/classbigip_1_1Transaction.html#a79171c3ff194b03b16abc22c370852b5)
first. To ask for a safe stop, call
[`Run::stop()`](../../../c-family-api/classbigip_1_1Run.html#a5091e667ee01b50cd47571eb5be5a509)
and inspect the returned state. After possible submission, resolve an
in-doubt result from the original run. Use `Outcome::revert()` for a checked
inverse of a committed effect.

The [C++ adaptor tests](../tests/adaptor/adaptor_test.cpp) check cancellation
before the call and after admission. They verify zero writes before admission
and one commit on the same run after a timeout or cancel.
[Admission and caller waits](../../../docs/design/async-calls.md#run-admission-and-caller-waits) ·
[Run recovery and safe stop](../../../docs/design/async-calls.md#recovering-an-admitted-run)

<a id="cpp-lost-commit-reply-fixture"></a>

## Recover a lost commit reply

The fixture applies a pool-member ratio change and drops the native reply.
[Commit](../../../c-family-api/classbigip_1_1Transaction.html#a092bd6bca88658be90d212c16b8a16cd) returns an
in-doubt error with `maybe-delivered`. Read the admitted run's status.
In this fixture the adaptor holds one run. It recovers that run, reopens it
by ID and reads the outcome.

```cpp
const auto run = tx.run().value();
const auto state = run.status().state;
if (state == "in-doubt") {
    adaptor.recover();
    const auto later = adaptor.run(run.id());
    const auto outcome = later.outcome();
}
```

[Adaptor recovery](../../../c-family-api/classbigip_1_1Adaptor.html#a2fd073ebd5bee1f73621d54e5e09b863) ·
[Open an existing run](../../../c-family-api/classbigip_1_1Adaptor.html#ad6d745153447fab02847fcd463d21362) ·
[Run outcome](../../../c-family-api/classbigip_1_1Run.html#a6d6ddefb00dc1d5a184132be8094fd87) ·
[In doubt](../../../docs/glossary.rst#term-In-doubt) ·
[Resolve an uncertain result](../../../docs/design/execution-timelines.md#recover-an-uncertain-result)

Install the [native SDK](../../../docs/build-bindings.md). Set `BIGIP_SDK`
to its directory with `include` and `lib` subdirectories. From the repository
or unpacked manual root, compile and run the fixture on Linux.

```sh
scratch=$(mktemp -d)
c++ -std=c++17 -I"$BIGIP_SDK/include" bindings/cpp/tests/driver/error_matrix.cpp \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o "$scratch/error-matrix"
printf 'rest-transaction/lost-after-apply\tapply\t0\t\n' | "$scratch/error-matrix"
```

Check for `applied=true`, `state=in-doubt`, `recovered=committed`,
`recovered_state=committed` and `sends=1`. The send count covers the target
commit request, which the recovery readback resolves without resubmitting
it. No device or credentials are required.

[Download the recovery fixture](../tests/driver/error_matrix.cpp)

<a id="cpp-complete-recovery-fixture"></a>

<details>
<summary>Complete C++ recovery fixture</summary>

<!-- example: source bindings/cpp/tests/driver/error_matrix.cpp -->

</details>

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
