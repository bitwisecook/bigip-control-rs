# Narrow TypeScript errors and recover an admitted run

The TypeScript and JavaScript bindings use the same runtime. Use
`isBigipError` to narrow a caught `unknown` to the discriminated error union.
The discriminator is `kind`. A run can be in doubt with a class such as
`unavailable`. Check the kind before the class.

[TypeScript guide](../../typescript.md)
· [Shared runtime workflow and complete script](../javascript/checked-execution.md)
· [Execution boundaries](../../../../docs/design/execution-timelines.md)
· [Terms](../../../../docs/glossary.rst#term-In-doubt)

## Handle error outcomes at the call site

`await tx.load()` reads the draft baseline. `tx.preview()` reports its
blockers synchronously from that evidence. `await tx.commit()` can admit a
change before its caller finishes waiting.

An aborted wait rejects with `signal.reason`, which may be outside the
`BigipError` union. An admitted run can continue after that rejection.
Inspect `tx.run`. If it holds a run, call `outcome()` with a fresh signal or
with no signal. The [shared Node.js cancellation test](../javascript/checked-execution.md#stop-a-wait-at-the-admission-boundary)
shows both sides of admission.

<a id="narrow-a-checked-result"></a>

<!-- example-links: dynamic-typescript-recover -->

```typescript
import { isBigipError, type Adaptor, type Transaction } from "bigip-control";

async function settle(adaptor: Adaptor, tx: Transaction): Promise<boolean> {
  try {
    return (await tx.commit()).committed;
  } catch (error: unknown) {
    if (!isBigipError(error)) throw error;
    // The reply was lost. Read the device to get the result of the same run.
    if (error.kind === "in-doubt") {
      const run = await adaptor.run(error.run.id);
      return (await run.outcome()).committed;
    }
    // Some participants have the change, and some do not. Show the reason for each.
    if (error.kind === "partial") {
      for (const [participant, failure] of error.outcomes) {
        console.log(participant, failure?.code);
      }
    }
    // Another error means that the device does not have the change.
    throw error;
  }
}
```

Keep the same journal and the recorded run ID when you restart. Inspect
`run.status()` for the recorded state. `run.outcome()` may resolve the
attempt using readback. Log only
the fields the operator needs. To use the blocking entry point, import
from `bigip-control/sync` and use the matching synchronous types.

<a id="typed-execution-diagram"></a>

<!-- diagram: linked execution-flow -->

![The run record connects a failed wait to the same admitted operation.](../../../../docs/guides/execution-flow.svg)

[Transaction reference](../../../../typescript-api/classes/Transaction.html)
· [Structured error fields](../../../../docs/design/errors.md#structured-fields)
· [Run and caller waits](../../../../docs/design/async-calls.md)

## Run the same fixture as JavaScript

Run the [complete fixture](../../test/adaptor/error-matrix.fixture.mjs) with
Node.js and the installed SDK. It tests the shared runtime used by
TypeScript. Both commands use the same synthetic devices, inputs and
qualification rules as the JavaScript guide.

```sh
printf '%s\t%s\t%s\t%s\n' \
  rest-transaction/status-400 skip 400 '{"code":400,"message":"the fixture refused it","errorStack":[]}' \
  rest-transaction/lost-after-apply apply 0 '' |
  node bindings/js/test/adaptor/error-matrix.fixture.mjs
```

Check one answered refusal and one recovered commit. Each row says
`sends=1`. See the [JavaScript guide](../javascript/checked-execution.md#replay-the-fixture-cases)
for the partial error record and the equivalent blocking invocation.

[Check a typed change](../../typescript.md#types-of-a-change)
· [Plan the checkout estate](../../typescript.md#typed-estate-deployment)
