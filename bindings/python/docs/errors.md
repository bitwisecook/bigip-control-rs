# Handle BIG-IP errors in Python

Choose the next action from the last evidence the library has. Use
`BigipError.code` and `BigipError.class_` for diagnostics. Keep the run or
stage ID after [admission](../../../docs/glossary.rst#term-Admission).

[Python `BigipError`](../../../python-api/api/bigip_control.errors.BigipError.html#bigip_control.errors.BigipError) ·
[Exception taxonomy](../../../docs/design/errors.md#one-taxonomy) ·
[Execution and recovery sequence](../../../docs/design/execution-timelines.md) ·
[Complete fixture](../examples/adaptor/inspect_errors.py)

## Choose the next action

| Result | What to do |
| --- | --- |
| Preview lists blockers | Resolve the named input, capability or evidence gap. Preview again before committing. |
| `StaleError`, often `bigip.preview.changed` | Read a fresh baseline and review a new proposal. The old preview's approval applies only to its old evidence. |
| `InDoubtError` | Keep `error.run.id`. Reopen the same journalled run and inspect or wait for its outcome. |
| `PartialError` | Inspect `error.outcomes` and the saved estate stage status. A participant with `None` in the outcomes succeeded. Follow the stage's recovery or compensation policy. |
| `TimeoutError` from a caller wait or `asyncio.CancelledError` | Check whether admission occurred. Keep the run handle if it exists. Continue its wait or recover it. |
| `IntegrityError` | Hold the change. Inspect the identity or evidence mismatch before further writes. |

Use `except PartialError` to read the full participant result. With
`except*`, inspect the subgroup's `exceptions` for the matching failures.
Its `outcomes` still reports the full participant result.

A caller wait limit and a device execution deadline are separate.
`DeadlineError` reports a run deadline before possible delivery. See
[the cancellation example](../../../docs/design/async-calls.md#python-async-commit-fixture)
for a wait that ends after admission.

## Interpret request delivery

[Delivery](../../../docs/glossary.rst#term-Delivery) describes one exchange. Use the operation's retry advice and durable
outcome before deciding what to do next.

- `not-sent` means the transport has evidence that it did not send the request.
  Check the error class and retry advice. Other attempts or participants can
  still have changed state.
- `answered` means the device replied. Inspect the reply class and verified
  outcome. A response can report a refusal.
- `maybe-delivered` means the request can have reached the device. Resolve the
  existing attempt before planning another write.

<a id="python-error-recover-example"></a>

## Recover a lost commit reply

<a id="python-recover-run-flow"></a>

<!-- diagram: linked execution-flow -->

![After admission, the worker records the attempt. The caller uses the same run to inspect its status or continue recovery.](../../../docs/guides/execution-flow.svg)

The complete fixture catches an [in-doubt](../../../docs/glossary.rst#term-In-doubt) result from a commit. It keeps the
run identity, reopens the same durable journal and verifies one device commit.

<!-- example-links: python-error-recovery -->

```python
try:
    transaction.commit()
except InDoubtError as error:
    run_id = error.run.id
    delivery = error.last_attempt.delivery
```

Open an adaptor with the original journal and authority configuration. Use
`adaptor.run(run_id).status()` to inspect the recorded state. Use
`adaptor.run(run_id).outcome()` to read or continue the result. A safe stop is
a separate request. To undo a verified change, use the relevant checked
`revert()` path and verify the resulting state.

[Run status and outcome](../../../docs/design/async-calls.md#recovering-an-admitted-run) ·
[Estate recovery cases](../../../docs/design/estate-recovery-matrix.md)

## Log stable diagnostics

Record the exception class, `code`, `class_`, `retry` and `delivery`.
Include the run ID and participant when they are relevant to recovery. For a
partial result, record each participant's outcome. Keep native text, request
bodies, credentials and secret values out of routine logs. Select program
behaviour from structured fields.

## Run the checked-error fixture

<a id="python-errors-fixture"></a>

Use an installed Python binding. Run the
[complete script](../examples/adaptor/inspect_errors.py) from the repository root.

```bash
python bindings/python/examples/adaptor/inspect_errors.py
```

```text
Stale: bigip.preview.changed, refresh
Uncertain: maybe-delivered, one verified commit
Partial: east 6, west 2
```

The stale scenario checks a GET-only exchange. The uncertain scenario verifies
the same committed run after reopening its journal. The partial scenario checks
both participant ratios and stage status.
