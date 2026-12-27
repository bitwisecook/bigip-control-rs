# Handle Tcl errors and recover a run

[Tcl manual](index.md) · [Adaptor reference](reference/adaptor/adaptor.md#errors) · [Shared execution design](../../../docs/design/execution-timelines.md) · [Glossary](../../../docs/glossary.rst)

The binding reports Tcl errors with `-errorcode` set to
`{BIGIP TYPE code fields}`. Match `TYPE` with `try … trap` for the
conditions your program handles. The fourth item is a dictionary. Use its
`delivery` value to check what the adaptor knows about the exchange. The
`::bigip::retryable` command gives the retry decision for the caught options.

[Admission](../../../docs/glossary.rst#term-Admission) ·
[Delivery](../../../docs/glossary.rst#term-Delivery) ·
[In doubt](../../../docs/glossary.rst#term-In-doubt) ·
[Recover an admitted run](../../../docs/design/async-calls.md#recovering-an-admitted-run)

## Recover after a lost commit reply

For `BIGIP IN-DOUBT`, save the run ID from the fields dictionary.
Open it with `$adaptor run $run_id` using the same journal.
`$run status` reads the recorded state without contacting BIG-IP.
`$run outcome` can contact BIG-IP to continue that run. Keep the same ID and
journal if the result stays in doubt. `$run stop` asks for a safe stop and
cannot undo a change that reached BIG-IP. The adaptor's `recover` method
can advance every unsettled run.

<a id="tcl-execution-flow"></a>

<!-- diagram: linked tcl-named-run-flow -->

![After admission, the saved run ID finds one run. Status reads the journal, outcome can continue the run, and stop asks for a safe end.](../../diagrams/durable-run.svg)

<a id="reopen-the-named-tcl-run"></a>

<!-- example-links: tcl-named-run -->

```tcl
set fields [lindex [dict get $options -errorcode] 3]
set active [$adaptor run [dict get $fields run]]
set previous [dict get [$active status] state]
set result [$active outcome]
set applied [$result committed]
puts "$previous $applied"
```

The example supplies `options` from its `IN-DOUBT` trap.
It prints `in-doubt 1` for this excerpt. The full script verifies that
the device received one commit. Use a durable
[journal](../../../docs/glossary.rst#term-Journal) for a connected run
that must be reopened after the process ends.

The [shared recovery scenario](../../../docs/guides/binding-workflows.md#recover-after-a-lost-reply)
shows where the reply disappears. The fixture changes one pool member
in memory and sends no device request.

[Adaptor run](../../../tcl-api/Adaptor.html#run)
· [Run status](../../../tcl-api/Run.html#status)
· [Run outcome](../../../tcl-api/Run.html#outcome)
· [Same-run recovery contract](../../../docs/design/async-calls.md#recovering-an-admitted-run)

[Download the full Tcl example](../examples/adaptor/recover_reply.tcl).

<!-- example: source bindings/tcl/examples/adaptor/recover_reply.tcl -->

With version 2.0 of `bigip::binding` on Tcl's package path, run from the
source tree or unpacked manual:

```sh
tclsh bindings/tcl/examples/adaptor/recover_reply.tcl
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
