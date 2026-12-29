# Inspect typed archive observations in TypeScript

The TypeScript binding uses the [same read-only archive driver](../javascript/archive-observation.md)
as JavaScript. Keep the requested class, its key and the view together.
A typed getter can still lack source evidence for one of its fields.

[TypeScript guide](../../typescript.md)
· [Native View](../../../../typescript-api/classes/View.html)
· [Observation](../../../../docs/glossary.rst#term-Observation)

## Retain the identity and field evidence

The excerpt assumes an open archive `Device`. The key selects one
virtual server by its complete name. The awaited load reads that key.
The class lookup and field-state lookup read from the resulting view.

<a id="check-the-listeners-rules"></a>

<!-- example-links: dynamic-typescript-archive -->

```typescript
import type { Device } from "bigip-control";
import { Virtual } from "bigip-control/model/ltm";

async function rulesState(device: Device) {
  const key = Virtual.keyOf(device, "/Tenant/App/without-rules");
  const view = await device.load({ keys: [key] });
  const listener = Virtual.find(view, key);
  return listener?.fieldState("rules").state;
}
```

[Device.load](../../../../typescript-api/classes/Device.html#load)
· [ObservedObject](../../../../typescript-api/classes/ObservedObject.html)

An `unset` state is evidence that the object lacks a configured value.
An `unread` state means the source did not establish the field. Read
the [model states](../../../../docs/design/object-model.md#read-evidence-and-draft-changes)
before using the result as a baseline.

<a id="typed-archive-observation-diagram"></a>

<!-- diagram: linked observation-flow -->

![A load records evidence in the view. Later property reads use that view.](../../../../docs/guides/observation-flow.svg)

## Run the complete typed example

Install the Node.js package and use a supported Node version. The
[complete TypeScript script](../../examples/adaptor/archive.mts) uses the
same SCF fixture and archive semantics as the JavaScript guide.

```sh
node bindings/js/examples/adaptor/archive.mts scf fixtures/archive-objects.scf
```

Check `/Tenant/App/backend`, `tcp 5 16`, and `no rules` in the output.
[Archive reference](../../../../reference/typescript/archive/index.html)
· [Check a typed change](checked-execution.md)
