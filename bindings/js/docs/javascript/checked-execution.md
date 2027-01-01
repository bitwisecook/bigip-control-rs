# Check and recover a JavaScript change

Use the Node.js [adaptor](../../../../docs/design/layers.md#the-adaptor) to read
the baseline, inspect the preview and submit a checked change. Use a
[durable journal](../../../../docs/glossary.rst#term-Journal) for a connected
operation that another process must recover.

[Node.js manual](../../README.md) · [TypeScript guide](../typescript/checked-execution.md)
· [Transaction reference](../../../../typescript-api/classes/Transaction.html)
· [Execution and recovery sequence](../../../../docs/design/execution-timelines.md)

## Read the preview before admission

The example uses a configured `Device` and an existing pool member.
`transaction()` creates a draft. `load()` reads its baseline. `preview()`
uses that evidence to report changes and blockers.

<a id="preview-a-pool-change"></a>

<!-- example-links: dynamic-javascript-preview -->

```javascript
const pool = device.key("ltm/pool", "/P/checkout");
const tx = device.transaction({ requestId: "review-pool" });
tx.set(pool, ["members", "/P/web1:8443", "ratio"], 5);
await tx.load();
const report = tx.preview();
for (const blocker of report.blockers) console.log(blocker.code);
```

[Preview](../../../../typescript-api/classes/Transaction.html#preview) returns
local plan information. Read a blocker before submitting. For a stale
baseline, read again and review the new preview. A preview or a refused
admission does not create a deployment result.

<a id="checked-execution-diagram"></a>

<!-- diagram: linked execution-flow -->

![An admitted run records the attempt and can be reopened to inspect the result.](../../../../docs/guides/execution-flow.svg)

[Diagram source](../../../../docs/guides/execution-flow.dot)

## Interpret a refused or uncertain result

`await tx.commit()` asks the adaptor to admit the change, then waits for its
result. The main entry point uses promises. The
[`bigip-control/sync` entry](../../README.md#the-sync-entry) blocks the caller.
It uses the same preview and journal contracts.

| Evidence | Decision |
| --- | --- |
| Preview blockers | Inspect `preview.blockers` and update the draft or environment. |
| Answered refusal | Keep the outcome. Use the error class and retry advice to decide what to change before a new attempt. |
| `InDoubtError` | Read `error.run.id`. Reopen the same journal and inspect that run. |
| `PartialError` | Inspect each tuple in `error.outcomes`. Retain the successful effects and resolve failed or uncertain participants before a new operation. |

The run can continue after a caller wait stops. Use the same handle.
`run.status()` reads its recorded state. `run.outcome()` may resolve an
uncertain attempt using readback. Keep the run if the evidence is still
incomplete. In logs,
prefer `code`, `kind`, `delivery` and the run ID. Treat device replies and
exception causes as potentially sensitive.

<a id="recover-the-same-run"></a>

<!-- example-links: dynamic-javascript-recover -->

```javascript
import { InDoubtError } from "bigip-control";

try {
  await tx.commit();
} catch (error) {
  // The reply was lost. The device can have the change, or not.
  if (!(error instanceof InDoubtError)) throw error;
  // Find the run again by its ID, and read its state from the journal.
  const run = await adaptor.run(error.run.id);
  console.log((await run.status()).state);
  // Now read the device to get the result. This does not send the change again.
  const settled = await run.outcome();
  console.log(settled.committed);
}
```

[Run](../../../../typescript-api/classes/Run.html) · [Error fields and delivery](../../../../docs/design/errors.md#structured-fields)
· [Restart with a saved run](../../../../docs/design/async-calls.md#recovering-an-admitted-run)

## Stop a wait at the admission boundary

The promise rejects with `signal.reason` in both cases. If cancellation ends
qualification before admission, the fixture records no run and no writes.
Once the core admits the run, the caller can stop waiting and inspect the
same run through `tx.run`. Call `outcome()` with a fresh signal or with no
signal to wait for that run.

<a id="inspect-an-admitted-run"></a>

<!-- example-links: node-admission-boundary -->

```javascript
// Start the commit, and wait until the request is at the driver.
const committed = tx.commit({ signal: controller.signal });
await driver.arrived;
// Stop the wait. The promise gives the reason, but the run continues.
controller.abort(reason);
await assert.rejects(committed, error => error === reason);
// Let the driver reply, and wait for the result of the same run.
const admitted = tx.run;
assert.ok(admitted);
driver.release();
const receipt = await admitted.outcome();
assert.equal(receipt.committed, true);
```

This excerpt uses the fixture driver to hold the first write after admission.
It releases the write after the promise rejects. The complete test checks that
the run commits once and its ID stays the same.

With the installed Node.js package, run the
[complete test](../../test/adaptor/call.test.mjs). Keep its
[fixture helpers](../../test/adaptor/lab.mjs) and
[worker fixture](../../test/adaptor/worker.fixture.mjs) in the same folder.
All three files are in the source tree and the unpacked manual.

```sh
BIGIP_NATIVE_REQUIRED=1 node --test bindings/js/test/adaptor/call.test.mjs
```

Expect the cases to pass, including the held read before admission and held
write after admission. The suite uses a memory fixture with no BIG-IP address
or credentials. `BIGIP_NATIVE_REQUIRED=1` makes a missing native module fail
the test.

[Run admission and caller waits](../../../../docs/design/async-calls.md#run-admission-and-caller-waits) ·
[Cancellation](../../../../docs/glossary.rst#term-Cancellation) ·
[Transaction commit](../../../../typescript-api/classes/Transaction.html#commit)

## Replay the fixture cases

Install the Node.js package. Run these commands from the source tree or the
unpacked manual. The [complete exchange fixture](../../test/adaptor/error-matrix.fixture.mjs)
uses a memory device and takes tab-separated cases on standard input.

```sh
printf '%s\t%s\t%s\t%s\n' \
  rest-transaction/status-400 skip 400 '{"code":400,"message":"the fixture refused it","errorStack":[]}' \
  rest-transaction/lost-after-apply apply 0 '' |
  node bindings/js/test/adaptor/error-matrix.fixture.mjs
```

The first row reports `state=refused`, `applied=false` and one send. The
second reports `state=in-doubt` and `recovered_state=committed`. Its send
count stays at one. Use the same command with `sync` after the script path
to replay the blocking entry point.

Use the [structured error fixture](../../test/adaptor/errors.fixture.mjs) from a
built source checkout to check the partial-record shape independently of
appliance behaviour. The fixture imports the compiled binding in
`bindings/js/dist`:

```sh
python3 bindings/tests/test_errors.py js -- node bindings/js/test/adaptor/errors.fixture.mjs
```

It compares the constituent outcomes and their error fields against the
[shared error records](../../../tests/errors.json).

## Continue to the deployment examples

- [Read and change a pool](../../README.md#change-an-object)
- [Rehearse a checkout estate](../../README.md#rehearse-an-estate)
- [Map application input to devices and objects](../../../../docs/design/checkout-workload.md)
