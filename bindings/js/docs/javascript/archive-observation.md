# Read a saved topology in JavaScript

Use [ArchiveDriver](../../../../typescript-api/classes/ArchiveDriver.html)
to load observations from a saved SCF, UCS or QKView. Use a
[View](../../../../typescript-api/classes/View.html) to follow object
references in the data the driver returned.

[JavaScript manual](../../README.md) · [Typed version](../typescript/archive-observation.md)
· [Archive formats](../../../../docs/guides/model-and-archives.md#archive-formats-and-provenance)

## Open the snapshot and follow a link

Supply the file and its format. `await device.load()` reads the saved file.
The resulting [observation](../../../../docs/glossary.rst#term-Observation) is
evidence from that snapshot. Reading its properties makes no new load.
Explicitly load a new view to inspect another source or capture.

<a id="read-the-checkout-listener"></a>

<!-- example-links: dynamic-javascript-archive -->

```javascript
import { Adaptor, ArchiveDriver, Connection } from "bigip-control";
import { Virtual } from "bigip-control/model/ltm";

// Open the saved configuration as a device.
const driver = new ArchiveDriver(Connection.file("fixtures/archive-objects.scf"), { format: "scf" });
const adaptor = await Adaptor.open({ archive: driver });
const device = adaptor.device("archive");
// Load the virtual servers, and follow their links. This is the only step that reads.
const view = await device.load({ kind: "ltm/virtual", follow: ["default-pool.monitor", "rules"] });
// Go from the virtual server to its pool. The link uses the view.
const listener = view.get(Virtual, "/Tenant/App/checkout");
console.log(listener?.defaultPool?.name);
await adaptor.close();
```

[Device.load](../../../../typescript-api/classes/Device.html#load)
· [View.get](../../../../typescript-api/classes/View.html#get)
· [View.observation](../../../../typescript-api/classes/View.html#observation)
· [ObservedObject](../../../../typescript-api/classes/ObservedObject.html)

<a id="archive-observation-diagram"></a>

<!-- diagram: linked observation-flow -->

![An explicit load produces the view. A connected transaction uses starting evidence to form a separate draft and preview.](../../../../docs/guides/observation-flow.svg)

The archive workflow stops at the view. The [connected change guide](checked-execution.md)
shows how the starting evidence also relates to execution.

## Distinguish missing data from an empty collection

`view.observation(key)` returns `undefined` when the view has no matching
observation. Check an existing observation's `presence` for evidence of
absence. A present pool with a known empty membership has no members.
An unread membership supplies insufficient evidence. Use `fieldState()`
before relying on a field that the source can omit. In the example, the
`rules` state of `/Tenant/App/without-rules` is `unset`.

## Run the complete archive example

Install the Node.js package. Run the
[complete script](../../examples/adaptor/archive.mjs) from the source
tree or unpacked manual:

```sh
node bindings/js/examples/adaptor/archive.mjs scf fixtures/archive-objects.scf
```

It prints listener `2001:db8::10%0.443`, pool `/Tenant/App/backend`,
TCP monitor timing `tcp 5 16`, and `no rules` for the second listener.
It reads the Wide IP and DNS pool separately.

[Archive reference](../../../../reference/javascript/archive/index.html)
· [Object identity and evidence](../../../../docs/design/object-model.md#read-evidence-and-draft-changes)
