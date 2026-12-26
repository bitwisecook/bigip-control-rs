# Handle Tcl errors and recover a run

[Tcl manual](index.md) · [Adaptor reference](reference/adaptor/adaptor.md#errors) · [Shared execution design](../../../docs/design/execution-timelines.md) · [Glossary](../../../docs/glossary.rst)

The binding reports Tcl errors with `-errorcode` set to
`{BIGIP TYPE code fields}`. Match `TYPE` with `try … trap` for the
conditions your program handles. The fourth item is a dictionary. Use its
`delivery` value to check what the adaptor knows about the exchange. The
`::bigip::retryable` command gives the retry decision for the caught options.

## Recover after a lost commit reply

For `BIGIP IN-DOUBT`, save the run ID from the fields dictionary. Use
`$adaptor recover`, then open the same run with `$adaptor run $run_id`.
Read its outcome, without creating or committing a new transaction.

The [shared recovery scenario](../../../docs/guides/binding-workflows.md#recover-after-a-lost-reply)
shows where the reply disappears. The example changes one member in an
in-memory device. It then verifies the outcome and the count of native commit
requests.

[Download the full Tcl example](../examples/adaptor/recover_reply.tcl).

<!-- example: source bindings/tcl/examples/adaptor/recover_reply.tcl -->

With version 2.0 of `bigip::binding` on Tcl's package path, run:

```sh
tclsh recover_reply.tcl
```

```text
Commit reply: maybe-delivered
Recovered: committed
Commit requests: 1
```

## Handle a stopped wait

Use `-timeout` on calls that accept a wait limit. A timeout ends the caller
wait and gives the code `bigip.wait.timeout`. An admitted run can still finish.
Get the run with `$tx run` if needed. See
[waits and callbacks](reference/adaptor/adaptor.md#waits-and-callbacks) before
you use Tcl callbacks or `interp cancel`.
