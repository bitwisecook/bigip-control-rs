# Get started with BIG-IP in Node.js

[Node.js API](../../../typescript-api/index.html) ·
[Architecture](../../../docs/design/layers.md#the-adaptor)

Use the installed `bigip-control` package to read a saved configuration,
check a pool change and rehearse an estate rollout. Both languages use the
same examples. Run the commands from the source tree or unpacked manual.
The commands use local input and in-memory devices. They need no BIG-IP
address or credentials. The examples below ran with Node.js 26.15.1.

## Read a saved listener and TLS association

The [archive example](../examples/adaptor/archive-evidence.mts) opens a saved
SCF as an authority, loads one listener and follows its default pool.

```sh
node bindings/js/examples/adaptor/archive-evidence.mts
```

```text
snapshot present /Tenant/App/backend
```

`present` describes the [observation](../../../docs/glossary.rst#term-Observation)
from that file. Direct property access uses the loaded view.

<a id="node-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An archive read returns a view. A connected transaction uses starting evidence to compute a separate draft and preview.](../../../docs/guides/observation-flow.svg)

Use the [certificate path example](../examples/adaptor/certificate_path.mts)
with the [saved UCS](../../../fixtures/tls-path/backup.ucs) to follow a
client SSL profile to its certificate and key. The script compares the
pair and prints its status.

```sh
node bindings/js/examples/adaptor/certificate_path.mts fixtures/tls-path/backup.ucs /Shop/checkout
```

```text
certificate /Shop/shop.crt 4A0FC301
the pair matches
```

[ArchiveDriver](../../../typescript-api/classes/ArchiveDriver.html) ·
[Device.load](../../../typescript-api/classes/Device.html#load) ·
[ObservedObject](../../../typescript-api/classes/ObservedObject.html)

## Preview, commit and restore one pool member

The [checked pool example](../examples/adaptor/checked-pool-edit.mts) opens
an authority backed by a fixture. It changes the member ratio of
`/Common/web` from 2 to 5. The program checks that the preview leaves the
fixture at 2, reads 5 after commit and verifies 2 after the inverse.

<a id="inspect-the-preview"></a>

<!-- example-links: node-getting-started-preview -->

```typescript
await transaction.load();
const proposal = transaction.preview();
if (!proposal.ready) {
  throw new Error(proposal.blockers.map(blocker => blocker.code).join("\n"));
}
console.log(proposal.changes.length);
```

The excerpt assumes the fixture transaction from the full program.
It reports one proposed change after the baseline read. The complete
program uses the same [Transaction](../../../typescript-api/classes/Transaction.html)
and records the outcome of the commit.

```sh
node bindings/js/examples/adaptor/checked-pool-edit.mts
```

```text
true committed 5 2
```

[Execution sequence](../../../docs/design/execution-timelines.md#admit-and-commit) ·
[Resolve an uncertain result](../../../docs/design/execution-timelines.md#recover-an-uncertain-result)

## Create, change and remove an HTTPS virtual server

The [complete HTTPS program](../examples/adaptor/https_listener.mts) creates
a pool with one member, a client SSL profile and a virtual server. It uses
one transaction, so the device creates all the objects or none. The program
then reads the objects back, changes them, and removes them.

The second file is the same program in JavaScript.

```sh
node bindings/js/examples/adaptor/https_listener.mts
node bindings/js/examples/adaptor/https_listener.mjs
```

```text
192.0.2.10:443 shop.example.test -> /Common/192.0.2.21:8080 ratio 1
192.0.2.10:443 store.example.test -> /Common/192.0.2.21:8080 ratio 3
After the removal: /Common/other
```

The first line is the result of the creation. The second line shows the new
site name and the new ratio. The last line has only the pool of another
application, which the program does not change.

The program uses a simulated device. The profile uses the certificate and
key of its parent profile. The program does not install a certificate or a
private key, and no client connects to the virtual server.

## Rehearse checkout publication and rollback

Use the [checkout program](../examples/estate/estate.mts) and the shared
[rehearsal input](../../../fixtures/estate/checkout-rehearsal.json).
The fixture has one LTM writer and one DNS writer. In `deploy` mode it
prints `complete` and six successful writes. In `rollback` mode it
refuses the Wide IP write and restores the five earlier writes in reverse
order.

```sh
node bindings/js/examples/estate/estate.mts fixtures/estate/checkout-rehearsal.json deploy
node bindings/js/examples/estate/estate.mts fixtures/estate/checkout-rehearsal.json rollback
```

The rollback output starts with `rolled_back`. Its publication and
restore lines are:

```text
apply dns /Common/checkout.example.net false
restore dns /Common/checkout-a true
restore dns /Common/checkout-east true
restore east /Common/checkout true
restore east /Common/checkout-backend true
restore east /Common/checkout-tcp true
```

<a id="node-estate-plan"></a>

<!-- diagram: linked plan-flow -->

![The plan orders the changes. A connected executor needs current evidence and qualification for each participant.](../../../docs/guides/plan-flow.svg)

[EstateFixture.rehearse](../../../typescript-api/classes/EstateFixture.html#rehearse) ·
[Connected Estate.preview](../../../typescript-api/classes/Estate.html#preview) ·
[Interactive checkout timeline](../../../docs/design/diagrams/checkout-timeline.html)

## Evidence for the connected workflows

| Connected goal | Current Node.js exercise and API | Remaining live evidence |
| --- | --- | --- |
| Custom TLS and HTTPS listener | The UCS exercise reads the saved client SSL association. The pool fixture uses a checked edit and inverse. The Node `Device` API has no checked certificate/key file installation or removal operation. | Show protected installation of the disposable pair, attach it to the client SSL profile and virtual server, and observe HTTPS from a client. Verify the update and the ordered removal of listener, profile and unreferenced assets. Capture the matching client, Configuration utility and exported SCF from the same run. |
| Grouped LTM and BIG-IP DNS | `EstateFixture` checks dependency order in memory. A connected `Estate.preview()` reads its configured authorities and reports diagnostics. The Node `Estate` API exposes no grouped execution or ConfigSync operation. | Show checked LTM preparation with an explicit writer, peer convergence to its revision, and the expected serving state. Then verify GTM publication and its answer. Capture the staged and recovered outcomes, including the inverse or retirement after a refusal. |

[Connected estate contracts](../../../docs/design/layers.md#estate-transactions) ·
[Placement and native publication order](../../../docs/design/checkout-workload.md#preview-and-prepare) ·
[Acceptance evidence](../../../docs/design/acceptance-evidence.md)
