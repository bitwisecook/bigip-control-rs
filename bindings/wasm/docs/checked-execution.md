# Inspect and recover a browser fixture

Use the browser WebAssembly package to read a saved archive, plan an
estate or change a memory fixture. For connected deployment and
durable recovery across processes, use a [native host](../../../docs/design/layers.md#the-adaptor)
and its journal.

[Browser manual](../README.md) · [Browser API](../../../wasm-api/index.html)
· [Preview and recovery boundaries](../../../docs/design/execution-timelines.md)

## Initialise the fixture and read the result

Initialise the Wasm module and its browser clock once before you call the
native fixture classes. Keep the original adaptor and Wasm instance while
inspection or recovery is pending. A new adaptor starts a new in-memory
journal even when it uses the same fixture.

<a id="read-the-error-record"></a>

A fixture `commit()` call is synchronous. The browser has no
thread-blocking wait. Native Wasm fixture classes throw errors as JSON
strings. Check `kind`, `code`, `delivery` and `retry.advice` before you
act. In the typed browser helpers, use
[`isBigipError`](../../../wasm-api/functions/isBigipError.html) to recognise
structured JavaScript error objects. The
[binding protocol guide](invoke.md#interpret-the-envelope) shows how to read
an error from a protocol response.

`run.status()` reads the in-memory run record. `run.outcome()` continues
that run. Within the original adaptor, `adaptor.run(id)` reopens a run by
its ID. Use `adaptor.recover()` for a journal-wide recovery pass. It can
continue other unsettled fixture runs and returns their statuses as JSON.

<!-- example-links: dynamic-browser-recover -->

```javascript
try {
  transaction.commit();
} catch (error) {
  if (typeof error !== "string") throw error;
  const record = JSON.parse(error);
  if (record.kind !== "in-doubt") throw error;
  const run = transaction.run;
  if (!run) throw error;
  console.log(run.id, JSON.parse(run.status()).state);
  console.log(run.outcome().committed);
}
```

| Evidence | Decision |
| --- | --- |
| Preview blocker or `not-sent` read error | Check the missing evidence and retry advice. A browser caller can schedule a later read when the advice permits it. |
| `in-doubt` after a fixture commit | Inspect the same run in the original adaptor. Continue it with `run.outcome()`. |
| `rolled_back` with an empty pending list | The estate fixture reversed its earlier simulated changes. |
| Partial or pending result | Inspect each reported operation. Keep the fixture instance for evidence. A native host is required for connected execution and persistence. |

<a id="browser-recovery-diagram"></a>

<!-- diagram: linked execution-flow -->

![A run records an attempt before its result can be recovered. The browser fixture keeps the same instance for both steps.](../../../docs/guides/execution-flow.svg)

[Diagram source](../../../docs/guides/execution-flow.dot)
· [Delivery evidence](../../../docs/design/errors.md#use-delivery-evidence-to-choose-the-next-action)
· [In doubt](../../../docs/glossary.rst#term-In-doubt)

## Replay the complete fixture program

Install the Wasm package from the release bundle. Run the
[complete ABI fixture](../test/adaptor/commit.mjs) from the source tree or
unpacked manual. Node.js loads the same Wasm module and exercises its
browser-native classes. It makes no device request.

```sh
node bindings/wasm/test/adaptor/commit.mjs "file://$PWD/node_modules/bigip-control-wasm/index.js"
```

The checks pass without printed output. They cover commit and revert, a
read that fails before it can send a change, and a lost fixture commit
reply. The last case uses a journal-wide recovery pass with one unsettled
run. It reports `committed` with one recorded commit.

For a browser user interface, run the existing
[estate rehearsal](../README.md#preview-and-rehearse-an-estate-or-plan-a-canary).
Its checkout fixture shows a refused DNS publication and the five
restorations in reverse dependency order.

[Browser driver availability](../README.md#driver-availability)
· [The checkout deployment timeline](../../../docs/design/checkout-workload.md#checkout-timeline)
