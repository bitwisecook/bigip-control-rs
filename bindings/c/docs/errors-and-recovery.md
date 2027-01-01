# Handle BIG-IP errors in C

Open an adaptor with [`control.h`](../bigip/control.h). The native C
API is synchronous. Operations that can fail return `BIGIP_SUCCEEDED` or
`BIGIP_FAILED`. When requested, a failure returns a `bigip_error *`.
Release the owned error with `bigip_error_free()`.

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

Use `bigip_error_kind()` for an in-doubt or partial result, and
`bigip_error_class()` for the taxonomy. For a partial result, iterate
`bigip_error_outcome_count()`. A null item error indicates success.
The item errors and strings are borrowed from the parent handle.

Use `bigip_adaptor_run()` to reopen a recorded run ID with the original
journal and authority configuration. `bigip_run_status_of()` reads its
journal record. `bigip_run_outcome()` can contact BIG-IP to continue the run.

<a id="c-read-error-fields"></a>

```c
if (problem != NULL) {
    fprintf(stderr, "%s %s\n", bigip_error_code(problem),
            bigip_error_delivery(problem));
    bigip_error_free(problem);
}
```

[Stable code](../../../c-family-api/control_8h.html#a8e98ada08789f3d0874da9031d136191) ·
[Delivery field](../../../c-family-api/control_8h.html#a2a7e5e48554411a6d5c7ef18f4f85ec2) ·
[Journal status](../../../c-family-api/control_8h.html#ae042cae4c89c392123311f706ce1be9f)

## Continue after a caller wait ends

[`bigip_call_new()`](../../../c-family-api/control_8h.html#af03749735c9b839d9c00677926c47fa1)
sets a time limit from creation. Another thread can call
[`bigip_call_cancel()`](../../../c-family-api/control_8h.html#a9d24fbf67f00152d85ba78c4593e41cf)
to end current and later waits on that call. The wait reports
`bigip.wait.timeout` or `bigip.wait.cancelled`, both in class `cancelled`.
If the request ends before admission, the core sends no native write and
records no run. After admission the core can continue the run under its
own deadline.

Use `bigip_error_run()` for a reported run ID and
[`bigip_transaction_run()`](../../../c-family-api/control_8h.html#a11b877c9d01698de007854d3591e9ec5)
for the original draft's owned run handle. Copy a borrowed ID before freeing
its source. If the handle is still unavailable, preserve the request ID and
journal while admission settles. With just the request ID, use
[`bigip_adaptor_run_for_request()`](../../../c-family-api/control_8h.html#aefee78944fc40fd4300497d1436dee9c)
on the same journal.

For a known run, use a fresh call to set a new waiting budget. To have the
run handle before starting that budget, obtain it from
[`bigip_transaction_submit()`](../../../c-family-api/control_8h.html#a03d65adfe3226898f062a30a10c6ecd9).

<a id="c-wait-again-for-the-original-run"></a>

```c
bigip_result wait_again(const bigip_run *run, bigip_outcome **outcome,
                        bigip_error **problem) {
    bigip_call *fresh = bigip_call_new(10000);
    bigip_result result = bigip_run_outcome(run, fresh, outcome, problem);
    bigip_call_free(fresh);
    return result;
}
```

The caller still owns `run` and frees the returned outcome or error.
Use [`bigip_run_stop()`](../../../c-family-api/control_8h.html#a848b6e6fcb99f719dbbd4219c8d3ebc5)
to request a safe stop and read its resulting status. After possible
submission, continue inspecting the same run if the result is in doubt.
Use `bigip_outcome_revert()` for an applied change that needs a checked inverse.

The [C adaptor tests](../tests/adaptor/adaptor_test.c) cover a pre-cancelled
call and a cutoff after admission. The first leaves no run. The
after-admission cases continue the original run and assert one fixture commit.
[Admission and caller waits](../../../docs/design/async-calls.md#run-admission-and-caller-waits) ·
[Run recovery and safe stop](../../../docs/design/async-calls.md#recovering-an-admitted-run)

<a id="c-lost-commit-reply-fixture"></a>

## Recover a lost commit reply

The fixture applies a pool-member ratio change and drops the native reply.
[Commit](../../../c-family-api/control_8h.html#abe8b2a98ecab8e0021df60e9a59f2891)
returns an in-doubt error with `maybe-delivered`. The fixture prints and
frees that error, then gets the admitted run from the transaction. It reads
the status and recovers the only run in the fixture journal.

```c
// The transaction keeps its run, also after an error.
bigip_run *run = NULL;
assert(bigip_transaction_run(tx, &run));
if (print_state("state", run)) {
    // Let the library find the result of each run that is not complete. It reads the device.
    bigip_run_statuses *statuses = NULL;
    assert(bigip_adaptor_recover(adaptor, NULL, &statuses, NULL) == BIGIP_SUCCEEDED);
    bigip_run_statuses_free(statuses);
    // Open the same run by its ID, as a later process does, and show its result.
    bigip_run *later = NULL;
    assert(bigip_adaptor_run(adaptor, bigip_run_id(run), NULL, &later, NULL) ==
           BIGIP_SUCCEEDED);
    outcome = NULL;
    error = NULL;
    bigip_run_outcome(later, NULL, &outcome, &error);
    print_outcome("recovered", outcome, error);
    print_state("recovered_state", later);
    bigip_run_free(later);
}
bigip_run_free(run);
```

The original handle owns the ID string. Keep that handle alive while you
pass the ID to `bigip_adaptor_run()`. Free each run handle after its last
use. The fixture's output helpers free the status, outcome or error they
receive.

[Get an owned run](../../../c-family-api/control_8h.html#a11b877c9d01698de007854d3591e9ec5) ·
[Read the run ID](../../../c-family-api/control_8h.html#ab05884fc12ee35a8fa11248a70704bff) ·
[Open an existing run](../../../c-family-api/control_8h.html#a014bacb133ebaa3cb8c7c3d1b835573d) ·
[Run outcome](../../../c-family-api/control_8h.html#aae68039102b589111f4bc26d272a2010) ·
[In doubt](../../../docs/glossary.rst#term-In-doubt) ·
[Resolve an uncertain result](../../../docs/design/execution-timelines.md#recover-an-uncertain-result)

Install the [native SDK](../../../docs/build-bindings.md). Set `BIGIP_SDK`
to its absolute directory with `include` and `lib` subdirectories. From the
repository or unpacked manual root, compile and run the fixture on Linux.
The temporary directory preserves the fixture's relative header path.

```sh
scratch=$(mktemp -d)
mkdir -p "$scratch/tests/driver"
cp bindings/c/tests/driver/error_matrix.c "$scratch/tests/driver/"
ln -s "$BIGIP_SDK/include/c/bigip.h" "$scratch/bigip.h"
cc -std=c11 -I"$BIGIP_SDK/include/c" "$scratch/tests/driver/error_matrix.c" \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o "$scratch/error-matrix"
printf 'rest-transaction/lost-after-apply\tapply\t0\t\n' | "$scratch/error-matrix"
```

Check for `applied=true`, `state=in-doubt`, `recovered=committed`,
`recovered_state=committed` and `sends=1`. The send count covers the target
commit request. Recovery reads back that change without sending it again.
No device or credentials are required.

[Download the recovery fixture](../tests/driver/error_matrix.c)

<a id="c-complete-recovery-fixture"></a>

<details>
<summary>Complete C recovery fixture</summary>

<!-- example: source bindings/c/tests/driver/error_matrix.c -->

</details>

## Rehearse a refused publication

Install the native C SDK. From the repository root, set `BIGIP_SDK` to
the directory that contains its `include` and `lib` directories. This is the
Linux compile command. See the [build guide](../../../docs/build-bindings.md)
for native dependencies.

```sh
cc -std=c11 -I"$BIGIP_SDK/include" bindings/c/examples/estate/estate.c \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o /tmp/bigip-c-estate
/tmp/bigip-c-estate fixtures/estate/checkout-rehearsal.json
```

The example first prints `blockers 0` and `mode complete`. To test a refusal,
copy the fixture and add a top-level `reject` equal to its
`manifest.publication` value. Run the same command with the copy.
Check for `mode rolled_back`, rejected publication, accepted restore
receipts and an empty pending list.

[Download the source](../examples/estate/estate.c) ·
[Download the fixture](../../../fixtures/estate/checkout-rehearsal.json)

<a id="complete-estate-example"></a>

<details>
<summary>Complete C example</summary>

<!-- example: source bindings/c/examples/estate/estate.c -->

</details>
