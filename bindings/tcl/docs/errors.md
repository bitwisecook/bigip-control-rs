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

## Choose the next action

| Evidence | Decision |
| --- | --- |
| The preview has `blockers` | Correct the draft or its evidence, then preview again. |
| The error is settled | Use `::bigip::retryable` before you repeat the same call. |
| `BIGIP IN-DOUBT` | Save the run ID and [open the same run](#recover-after-a-lost-commit-reply). |
| `BIGIP PARTIAL` | Inspect each participant in the fields before another change. |
| `BIGIP CANCELLED bigip.wait.timeout` | [Find the admitted run](#handle-a-stopped-wait). It can still continue. |

### Read the blockers of a preview

`$tx preview` gives a dictionary. An unread baseline can give `ready` 0 with
an empty `blockers` list, so load the baseline first. Each blocker is a
dictionary with a `code`. A preview does not admit a run or send a change.

<a id="tcl-preview-blockers"></a>

```tcl
$tx load
set preview [$tx preview]
if {![dict get $preview ready]} {
    foreach blocker [dict get $preview blockers] {
        puts [dict get $blocker code]
    }
}
```

## Record stable diagnostics

Record the stable code, class, delivery and retry advice. Include the run or
stage ID when needed for recovery. Keep native request bodies, credentials
and secret values out of routine logs.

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

Use `-timeout` in milliseconds to limit one caller wait. The timeout raises
`{BIGIP CANCELLED bigip.wait.timeout …}`. If the run was admitted, it can
continue after the wait ends. Keep the transaction and its request ID while
admission settles. A run handle can be available through
[`$tx run`](../../../tcl-api/Transaction.html#run) after the wait ends.

<a id="continue-after-a-tcl-timeout"></a>

<!-- example-links: tcl-named-run -->

```tcl
try {
    # Wait for a maximum of 300 milliseconds.
    set result [$tx commit -timeout 300]
} trap {BIGIP CANCELLED bigip.wait.timeout} {message options} {
    # The wait stopped, but the run continues. The error has the ID of the run.
    set fields [lindex [dict get $options -errorcode] 3]
    if {[dict exists $fields run]} {
        set active [$adaptor run [dict get $fields run]]
    } else {
        set active [$tx run]
    }
    # If there is no run, the device has no change.
    if {$active eq {}} {
        return -options $options $message
    }
    puts [dict get [$active status] state]
    # Wait again for the same run, with a new time limit.
    set result [$active outcome -timeout 10000]
}
puts [$result committed]
```

This excerpt takes a staged transaction and its adaptor. The first wait
limits [`commit`](../../../tcl-api/Transaction.html#commit). After a timeout,
`status` reads the journal and `outcome` can contact BIG-IP to continue the
same attempt. The second timeout limits that wait separately. Preserve the
original run ID if waiting ends again.

A Tcl exchange or resolver can still need its interpreter to service
callbacks after the caller stops waiting. The next SDK wait or the Tcl event
loop can service them. Avoid calling the SDK from inside a callback that it
is waiting for. `interp cancel` gives a Tcl `TCL CANCEL` error and can also
interrupt the callback itself. See
[waits and callbacks](reference/adaptor/adaptor.md#waits-and-callbacks).

### Rehearse a timed-out wait

From the source checkout, use the installed package on Tcl's package path
and run the [native adaptor tests](../tests/adaptor/test-adaptor.tcl):

```sh
tclsh bindings/tcl/tests/adaptor/test-adaptor.tcl
```

In the [held-write case](../tests/adaptor/test-driver.tcl), the first native
write is held after admission. The case checks the timeout's run ID, services
callbacks with `vwait`, and verifies the original run commits once. A
separate case verifies `TCL CANCEL` and the admitted transaction's run
handle. The suite prints `Tcl <version>: adaptor layer verified`.

[Named-run diagram](#tcl-execution-flow) ·
[Cancellation](../../../docs/glossary.rst#term-Cancellation) ·
[Admission and caller waits](../../../docs/design/async-calls.md#run-admission-and-caller-waits)
