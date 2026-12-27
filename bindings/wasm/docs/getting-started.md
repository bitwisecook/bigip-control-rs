# Get started with BIG-IP in a browser

[Browser manual](../README.md) · [Browser API](../../../wasm-api/index.html) ·
[Architecture](../../../docs/design/layers.md#the-adaptor)

Use the browser package to inspect a saved listener, recover a fixture run
and rehearse a checkout rollout. The page reads files that you select. The examples need no BIG-IP
address or credentials. All fixture writes stay in memory.

## Serve the examples locally

From the source tree or unpacked browser manual, install the WebAssembly
package from a local bundle and start a local static server. Use the actual
path to your package file.

```sh
npm install --offline --no-audit --no-fund /path/to/wasm-package.tgz
python3 -m http.server 8000 --bind 127.0.0.1
```

The example pages import the installed package through their import maps.
Open them at the relative paths below on `http://127.0.0.1:8000`. Keep the
source tree or manual directory as the server root so package imports use
its `node_modules` directory.

## Read a saved listener and its pool

Open [the archive page](../examples/adaptor/archive.html) at
`/bindings/wasm/examples/adaptor/archive.html`. Set **Format** to **SCF** and
select the [saved SCF](../../../fixtures/archive-objects.scf). The
[complete module](../examples/adaptor/archive.mjs) reports these fields:

```json
{
  "destination": "2001:db8::10%0.443",
  "pool": "/Tenant/App/backend"
}
```

The same report includes the saved pool members, monitor policy, iRules and
Wide IP. It does not measure HTTPS or read the current configuration of a
connected BIG-IP. The page opens this SCF with the archive driver and copies
the [observation](../../../docs/glossary.rst#term-Observation) before releasing
the native view.

<a id="browser-getting-started-observation"></a>

<!-- diagram: linked observation-flow -->

![An archive read returns a view. A connected transaction uses starting evidence to compute a separate draft and preview.](../../../docs/guides/observation-flow.svg)

[loadedView](../../../wasm-api/functions/loadedView.html) ·
[Read saved evidence](archive-observation.md)

## Read a saved client TLS association

1. Open the [archive page](../examples/adaptor/archive.html).
2. Set **Report** to **Saved TLS association (UCS)**.
3. Select the [shared UCS fixture](../../../fixtures/tls-path/backup.ucs).

The report follows the saved listener `/Shop/checkout` to its client SSL
profile, then reads the linked certificate and key observations.

```json
{
  "listener": "/Shop/checkout",
  "associations": [{
    "profile": "/Shop/shop-tls",
    "certificate": "/Shop/shop.crt",
    "key": "/Shop/shop.key",
    "serialNumber": "4A0FC301"
  }]
}
```

[Read the complete browser module](../examples/adaptor/archive.mjs).
The report gives the archived file references and certificate serial.
Use the [native certificate example](../../js/docs/getting-started.md#read-a-saved-listener-and-tls-association)
for key comparison.

## Check and recover a fixture change

Use the [native browser fixture setup](checked-execution.md#initialise-the-native-browser-fixture)
to start one adaptor. Inspect a [blocked preview](checked-execution.md#inspect-a-blocked-browser-draft)
before committing. Then use the original run to
[recover after a lost reply](checked-execution.md#read-the-error-record).
The fixture records one commit after recovery.

## Rehearse checkout publication and rollback

Open [the estate page](../examples/estate/estate.html) at
`/bindings/wasm/examples/estate/estate.html`. Select the
[shared checkout fixture](../../../fixtures/estate/checkout-rehearsal.json).
Select **Deploy an estate fixture** and click **Run locally**. The report
has `outcome.mode` set to `complete` and records six successful writes.
Next select **Rehearse a publication failure** and click **Run locally**.
The report has `outcome.mode` set to `rolled_back` and `outcome.pending`
set to `[]`. It shows a refused Wide IP write and five successful restores
in reverse order.

<a id="browser-getting-started-rollback"></a>

<!-- example-links: browser-getting-started-rollback -->

```javascript
const estate = new EstateFixture(fixture.manifest, {
  observed: fixture.observed,
  reject: fixture.manifest.publication,
});
if (!estate.check().ready) throw new Error("fixture has a blocker");
const result = estate.rehearse();
console.log(result.mode, result.pending.length);
```

The excerpt assumes the browser module is initialised and `fixture` is
loaded. The [complete module](../examples/estate/estate.mjs) awaits module
initialisation and runs the fixture methods synchronously. The page awaits
both the file read and the module result. The excerpt prints `rolled_back 0`.

<a id="browser-getting-started-plan"></a>

<!-- diagram: linked plan-flow -->

![The plan orders changes by their dependencies. Connected execution needs evidence and qualification for each participant.](../../../docs/guides/plan-flow.svg)

[EstateFixture#rehearse](../../../wasm-api/classes/EstateFixture.html#rehearse) ·
[Interactive checkout timeline](../../../docs/design/diagrams/checkout-timeline.html)

## Evidence for the connected workflows

| Connected goal | Current browser exercise and API | Remaining live evidence |
| --- | --- | --- |
| Custom TLS and HTTPS listener | The SCF exercise reads saved topology. The UCS exercise reads the saved certificate and key association and certificate serial. The browser package has no connected device driver or protected file writer. | Use a qualified native host to stage the disposable pair, attach it to the client SSL profile and virtual server, and observe HTTPS. Verify the update, ordered retirement and matching client, Configuration utility and exported SCF evidence. |
| Grouped LTM and BIG-IP DNS | The fixture checks order and restoration in memory. The browser has no connected GTM, HA or ConfigSync executor. | Verify the writer, peer revision and serving state. Then verify GTM publication and its answer. Capture the inverse or retirement after a refusal. |

[Browser driver availability](../README.md#driver-availability) ·
[Connected estate contracts](../../../docs/design/layers.md#estate-transactions) ·
[Acceptance evidence](../../../docs/design/acceptance-evidence.md)
