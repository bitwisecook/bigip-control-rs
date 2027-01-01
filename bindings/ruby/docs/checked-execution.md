# Check and recover a Ruby change

Use the Ruby [adaptor](../../../docs/design/layers.md#the-adaptor) to read
the baseline, inspect the preview and submit a checked change. Use a
[durable journal](../../../docs/glossary.rst#term-Journal) when a later
process must recover a connected operation.

[Ruby manual](index.md) · [Native methods](../../../ruby-api/BigIP/Transaction.html)
· [Execution and recovery sequence](../../../docs/design/execution-timelines.md)

## Read the preview before admission

`device.transaction` makes a draft. `tx.load` reads its baseline. The
preview describes the proposed change and blockers, using that evidence.

<a id="preview-a-pool-change"></a>

<!-- example-links: dynamic-ruby-preview -->

```ruby
pool = device.key("ltm/pool", "/P/checkout")
tx = device.transaction(request_id: "review-pool")
tx.set(pool, ["members", "/P/web1:8443", "ratio"], 5)
tx.load
report = tx.preview
report.blockers.each { |blocker| puts blocker.code }
```

[Transaction](../../../ruby-api/BigIP/Transaction.html) · [Preview](../../../ruby-api/BigIP/Preview.html)

<a id="checked-execution-diagram"></a>

<!-- diagram: linked execution-flow -->

![An admitted run records the attempt and can be reopened to inspect the result.](../../../docs/guides/execution-flow.svg)

[Diagram source](../../../docs/guides/execution-flow.dot)

## Interpret a refused or uncertain result

`tx.commit` waits on the caller thread. While it waits, Ruby can run
another thread. If the caller wait times out after admission, the run
can continue. Reopen or inspect the same run. `run.status` reads its recorded
state. `run.outcome` may resolve an uncertain attempt using readback.

| Evidence | Decision |
| --- | --- |
| Preview blockers | Inspect `tx.preview.blockers`. Resolve the reason before submission. |
| Answered refusal | Keep the result. Inspect `error_class` and `retry_advice` before changing the request. |
| `BigIP::InDoubtError` | Read `error.run_id` and reopen the same run. |
| `BigIP::PartialError` | Read the participant and error pairs in `outcomes`. Retain the successful effects as you review what is unresolved. |

Use `BigIP::Error` to catch the shared adaptor error taxonomy. A timeout
after admission is different from an answered refusal. Prefer
`code`, `delivery` and the run ID in logs. Review any native details
before logging them.

<a id="recover-the-same-run"></a>

<!-- example-links: dynamic-ruby-recover -->

```ruby
begin
  tx.commit
rescue BigIP::InDoubtError => error
  # The reply was lost. Find the run again by its ID, and read its state from the journal.
  run = adaptor.run(error.run_id)
  status = run.status
  # Now read the device to get the result. This does not send the change again.
  outcome = run.outcome
  puts status.state
  puts outcome.committed?
end
```

[Run](../../../ruby-api/BigIP/Run.html)
· [Error fields and delivery](../../../docs/design/errors.md#structured-fields)
· [Restart with a saved run](../../../docs/design/async-calls.md#recovering-an-admitted-run)

## Find the admitted run after a wait ends

[`Transaction#submit`](../../../ruby-api/BigIP/Transaction.html#method-i-submit)
returns a run after admission. Save its ID before calling
[`Run#outcome`](../../../ruby-api/BigIP/Run.html#method-i-outcome)
when your program must handle the wait separately. Both methods can wait.

[`Transaction#commit`](../../../ruby-api/BigIP/Transaction.html#method-i-commit)
combines admission and the wait for the outcome. Its `timeout:` is in seconds.
If the wait expires, `BigIP::WaitTimeoutError` may carry the admitted run.
Keep the transaction so you can also check
[`Transaction#run`](../../../ruby-api/BigIP/Transaction.html#method-i-run).
A missing handle at that point does not establish that the request had no effect.
Preserve the request ID and journal for
[recovery after interruption](../../../docs/design/async-calls.md#recovering-an-admitted-run).

<a id="ruby-wait-timeout-example"></a>

<!-- example-links: ruby-wait-timeout -->

```ruby
begin
  # Wait for a maximum of one second.
  outcome = tx.commit(timeout: 1)
rescue BigIP::WaitTimeoutError => error
  # The wait stopped, but the run continues. If there is no run, the device has no change.
  run = error.run || tx.run
  raise if run.nil?

  status = run.status
  puts status.state
  # Wait again for the same run, with a new time limit.
  outcome = run.outcome(timeout: 30)
end
```

`run.status` reads the [journal](../../../docs/glossary.rst#term-Journal).
`run.outcome` can contact the device to continue the same run. Use
[`Adaptor#run`](../../../ruby-api/BigIP/Adaptor.html#method-i-run)
with the **run ID** and the original journal after a restart. To ask the engine
to stop at a safe point, call
[`Run#stop`](../../../ruby-api/BigIP/Run.html#method-i-stop)
and inspect the returned status.

The [complete wait fixture](../test/adaptor/wait_test.rb) holds the write in
memory. It checks that the caller receives the same run and that the fixture
applies the change once after the wait ends. From a source checkout with the
binding and its test dependencies installed, run the focused case.

```sh
ruby bindings/ruby/test/adaptor/wait_test.rb \
  --name test_a_limit_ends_a_held_wait_with_the_run
```

## Replay the fixture cases

Install the Ruby gem. Run these commands from the source tree or the
unpacked manual. The [complete exchange fixture](../test/driver/error_matrix.rb)
uses a memory device and takes tab-separated cases on standard input.

```sh
printf '%s\t%s\t%s\t%s\n' \
  rest-transaction/status-400 skip 400 '{"code":400,"message":"the fixture refused it","errorStack":[]}' \
  rest-transaction/lost-after-apply apply 0 '' |
  ruby bindings/ruby/test/driver/error_matrix.rb
```

The first row reports `state=refused`, `applied=false` and one send. The
second reports `state=in-doubt` and `recovered_state=committed`. Its send
count stays at one.

The [complete record fixture](../test/adaptor/errors_fixture.rb) checks a
partial error's constituent outcomes against the
[shared error records](../../tests/errors.json).

```sh
python3 bindings/tests/test_errors.py ruby -- ruby bindings/ruby/test/adaptor/errors_fixture.rb
```

[Rehearse the checkout estate](index.md#rehearse-a-failed-dns-publication)
· [Place the application on an estate](../../../docs/design/checkout-workload.md)
