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

A bounded `bigip_call` limits the wait. If it ends, check
`bigip_error_run()` or `bigip_transaction_run()` for an admitted run.
Copy the ID before freeing the source handle. Reopen with
`bigip_adaptor_run()`. Use `bigip_run_status_of()` for a journal read and
`bigip_run_outcome()` to continue or obtain the existing result.
Use `bigip_run_stop()` for a safe stop request. A checked inverse uses
`bigip_outcome_revert()`.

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
