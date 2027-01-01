# BIG-IP browser WebAssembly

[Read-only archive drivers](../../reference/wasm/archive/index.html)

[API and driver coverage](../coverage.md)

Build the browser API with the Rust Wasm target and the matching wasm-bindgen CLI.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo build --manifest-path bindings/wasm/Cargo.toml --target wasm32-unknown-unknown --locked --release --target-dir /tmp/bigip-wasm-build
wasm-bindgen --target web --out-dir dist /tmp/bigip-wasm-build/wasm32-unknown-unknown/release/bigip_control_wasm.wasm
```

If the build must have the pinned wasi-sdk clang, set `CC_wasm32_unknown_unknown`
to its path.

`make bundle` produces a Wasm package. Install the package file from the bundle
with `npm install /path/to/wasm-package.tgz`. Initialise the generated module
and give its `invoke` export to `useModule`, one time. Use this module as the entry
point of your browser bundler.

<!-- example: source bindings/wasm/examples/model/endpoint.mjs -->

`bigip-control-wasm/browser` parses endpoints and monitor policies, runs estate fixtures,
plans rollouts and decodes profiling data. Those operations use only data
in memory.

The module uses the [shared operation table](../README.md#requests-and-responses).
To build the API documentation, run
`cargo doc --manifest-path bindings/wasm/Cargo.toml --target wasm32-unknown-unknown --no-deps`.

## Getting Started

[Run the offline browser exercises](docs/getting-started.md) with the installed
package. Read a saved listener and rehearse successful and refused publication.

- [Inspect an HTTPS topology from an archive](#read-a-topology-snapshot).
  The archive can show a saved listener, pool and linked objects. Use
  a native host for TLS asset staging and connected writes.
- [Rehearse a checkout estate](#preview-and-rehearse-an-estate-or-plan-a-canary).
  Step through the [shared placement and publication timeline](../../docs/design/checkout-workload.md).
  The browser runs on input data and memory devices. Use a connected adaptor
  to verify HA peer convergence and publish to GTM.
- [Inspect an error and recover a fixture run](docs/checked-execution.md).

- [Read a saved listener and its pool in the browser](docs/archive-observation.md).

## Driver availability

Give each browser authority one `NativeDriver` with `NativeDrivers.addDriver`.
`NativeDriver.archive` reads an archive and `NativeDriver.fixture` uses an
in-memory device. `NativeDriver.ordered` combines drivers for the same fixture.
Use `driver.named(name)` to give each leaf a distinct, stable name when two
drivers of the same kind share an authority.
It does not add a connection to a live device.

Call `useBrowserClock` before using a cached fixture driver.
`NativeDevice.loadView` reads the source. Use `loadViewKept` to accept a retained
answer within a caller-supplied age limit. Both calls run synchronously in the
browser module. The [driver tree](../../docs/design/api/adaptor.md#driver-composition-diagram)
shows where the cache and selection rule are used.

`driverCapabilities` shows which drivers the package has. A browser can
[read a projected REST collection](#read-a-running-rest-projection) through a
GET exchange provided by the host. The fixture and archive drivers load
saved observations in process. It can also
[refresh selected inventory collections](#refresh-selected-inventory-collections).

The archive driver reads the bytes of a saved configuration. Use the SDK's
native drivers for these operations:

- arbitrary iControl REST requests and checked writes
- remote tmsh commands
- live samples of iRule timing
- reads, checks and changes of a declared application
- the resolvers that get the value of a secret, and the write of a secret

The browser can decode saved rule timing responses. It can run estate operations
on fixtures that you supply.

A transaction on a fixture device commits, reverts and recovers in the browser.
Call `useBrowserClock` one time first, because the module has no clock of its own.
Synchronous fixture calls cannot wait for a retry. Where a native host waits
and tries again, the call ends with its problem, and `retry` tells when you can call again. A wait that is
not for a new try ends with `bigip.call.no-wait`.

Use this module as the entry point of your browser bundler. It shows the driver
availability on the page.

<!-- example: source bindings/wasm/examples/transport/drivers.mjs -->

## Read a running REST projection

Use `readProjectedInventory` with an initialized module, the reviewed member
identity and a GET exchange. This example uses a same-origin relay already
bound to one authorized BIG-IP.

```javascript
import init, * as wasm from "bigip-control-wasm";
import { readProjectedInventory } from "bigip-control-wasm/browser";

// Load the WebAssembly module first.
await init();
// Read the interval of each HTTP monitor in Common, 100 objects at a time.
const inventory = await readProjectedInventory(
  {
    authority: "east",
    kind: "ltm/monitor/http",
    partition: "Common",
    fields: ["interval"],
    pageSize: 100,
    maxRows: 1000,
  },
  {
    module: wasm,
    // Name the device that must answer. Your relay sends each request to it.
    appliance: { member: verifiedMember, version: verifiedVersion, build: verifiedBuild },
    exchange: (path, signal) =>
      fetch("/bigip-relay" + path, { method: "GET", redirect: "error", signal }),
    signal: controller.signal,
  },
);
```

The relay owns appliance authentication and TLS verification. The page may
also supply an authorized direct browser exchange where the endpoint permits
that access. The SDK generates relative GET paths and verifies the member,
version and build before and after paging. It checks row budgets and
partitions and preserves integer generations as `bigint`. Each reply is
bounded to 16 MiB. Use the resulting rows for discovery.

To use the same configured HTTPS origin as connection and persistence reads,
call `rest.inventory(selection, wasm, options)` on a
[`BrowserRestDriver`](#look-up-live-connections). The options carry the chosen
authentication header and cancellation signal.

## Look up live connections

```js
import init, { lookupConnections } from "bigip-control-wasm";
import { BrowserRestDriver } from "bigip-control-wasm/browser";

await init();
// Name the device that must answer.
const rest = new BrowserRestDriver("https://management.example", {
  member: "machineId:reviewed-member",
  version: "21.1.0.4",
  build: "0.0.5",
}, lookupConnections);
// Find the connections to port 443 that go to this pool member.
const sample = await rest.lookupConnections({
  endpoints: { listener: { port: 443 }, origin: { ip: "192.0.2.25", port: 8443 } },
  maxRows: 100,
}, { token: tokenFromYourApplication, signal: AbortSignal.timeout(5000) });
console.log(sample.device.member, sample.connections);
```

Supply the member and running build from your reviewed inventory. A lookup
takes an explicit `token` or `authorization` header and uses the browser's
normal HTTPS certificate checks. Fetch goes directly to the configured
origin. The driver sends no telemetry and uses no SDK-operated service.
For a cross-origin deployment, the endpoint must allow the page's origin and
authentication header. Provide `Access-Control-Expose-Headers: X-F5-API-Status`
to surface the device's warning. If a cross-origin response has no visible
warning, the result records that the header's visibility is unconfirmed.
[Browser CORS requirements](https://developer.mozilla.org/en-US/docs/Web/HTTP/Guides/CORS)

The driver issues bounded GETs without automatic retries. It verifies the
physical member and build before and after the table, rejects redirects and
caps each response body at 2 MiB. An oversized or unproved table produces an
error. See the [shared connection evidence guide](../protocol/docs/connection-sample.md#find-a-flow-across-both-legs)
for the selector roles and limits of an observation.

## Count scoped persistence records

```js
import init, { lookupConnections, persistenceCount } from "bigip-control-wasm";
import { BrowserRestDriver } from "bigip-control-wasm/browser";

await init();
// Name the device that must answer.
const rest = new BrowserRestDriver("https://management.example", {
  member: "machineId:reviewed-member",
  version: "21.1.0.4",
  build: "0.0.5",
}, lookupConnections, persistenceCount);
// Count the persistence records of one pool member. The device gives a number, and no addresses of
// clients.
const sample = await rest.persistenceCount({
  by: "poolMember",
  pool: "/Tenant/App/checkout",
  ip: "192.0.2.25",
  routeDomain: 0,
  port: 8443,
}, { token: tokenFromYourApplication, signal: AbortSignal.timeout(12000) });
console.log(sample.device.member, sample.readStartedAt, sample.records);
```

Choose `client`, `node`, or an exact `poolMember` selector. The count is a
JavaScript `bigint`, and the observation identifies the verified member and
running build. A successful zero means the native response proved a complete
empty scope. A refusal, incomplete reply, or identity change rejects the read.

This operation requires permission for the iControl REST bash utility, in
addition to the version and member reads. It sends one fixed, read-only
projection to the configured HTTPS appliance. The device checks the bounded
native response and returns only a count. The browser does not receive
persistence rows or keys. No local process, retry, or SDK service participates.
The appliance command has its own deadline. Aborting Fetch stops the local wait.

For a cross-origin deployment, the configured HTTPS endpoint must permit
`GET` and `POST` and the selected authentication and JSON content headers
from your page's origin. Use a reviewed account, origin and certificate trust
configuration. Installed fixture verification covers the browser path.
Qualify utility availability and response format on your appliance build
before using the count in operational decisions.

## Draft an AS3 tenant

The browser compiles one AS3 tenant into the same local transaction as the
native SDK. The AS3 declaration owns the selected tenant's whole partition.
Supply the exact tenant and workload owner before sharing the draft for review.

```js
import init, {
  NativeAdaptor, NativeDrivers, NativeFixture, useBrowserClock,
} from "bigip-control-wasm";

// Load the WebAssembly module, and give it the clock of the browser.
await init();
useBrowserClock();
// Open an adaptor with one device. The device is only in memory.
const fixture = NativeFixture.withPool("/Shop/App/web", "[]");
const drivers = new NativeDrivers();
drivers.addFixture("site", fixture);
const adaptor = NativeAdaptor.open(drivers);
const device = adaptor.device("site");
// Put an AS3 declaration in a draft. This sends nothing to the device.
const draft = device.as3Workload(JSON.stringify({
  class: "ADC", schemaVersion: "3.50.0",
  Shop: {
    class: "Tenant",
    App: { class: "Application", web: { class: "Pool", members: [] } },
  },
}), "Shop", "payments", "shop-review");
try {
  // Show the owner and the ID that the draft keeps.
  const request = JSON.parse(draft.stored());
  console.log(request.owner, request.request_id);
} finally {
  // Release the memory of the module, in the reverse order.
  draft.free();
  device.free();
  adaptor.free();
  drivers.free();
  fixture.free();
}
```

Drafting performs no device request and admits no run. Save the JSON
returned by `draft.stored()` before freeing the draft. Pass that JSON to the
connected operator for review.

On a host with the native SDK, open the reviewed authority with its authorised
AS3 carrier. Restore the JSON on that same authority, run the comparison,
and review the preview. For example, with the synchronous Node binding:

```js
const draft = connectedAdaptor.device("site").restore(storedDraftJson);
try {
  draft.compare();
  const preview = draft.preview();
  console.log(preview.units, preview.warnings, preview.blockers);
} finally {
  draft.close();
}
```

The native restore checks the stored format, authority and preview digest.
Review the desired tenant and generated effects on the connected host before
any approval. Comparison performs an authorised AS3 dry-run. It can change
AS3's comparison state and leaves admission as a separate step. The browser
package has no connected comparison carrier.
See the [shared workload engine guide](../../docs/design/checkout-workload.md#as3)
for the transaction lifecycle and qualification.

## Preview a REST request target

Call `Route.requestTarget` with a v21 template, path keys and optional
query values. Do not escape the keys. The package contains a compact list of
templates.

Use this module as the entry point of your browser bundler. It shows the encoded
request target and does not open a connection.

<!-- example: source bindings/wasm/examples/driver/rest-target.mjs -->

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. `Declaration.plan` compares two declarations and shows each
change. It opens no connection.

Use this module as the entry point of your browser bundler. It shows the plan on
the page.

`declaration.compare` compares a declaration with a saved response. The `detail` of
an error has the `reason`. This package cannot connect to a device or rehearse a plan.

<!-- example: source bindings/wasm/examples/driver/declared.mjs -->

[Rules and limits](../protocol/docs/declared.md)

## Find the source of each secret

A plan has a token in place of each secret. `estateSecrets` lists the tokens for each
authority, and a secret map gives the source and the location of each one. The map
contains no secret. This module cannot get or write a value, because a page is not a
safe place for one. Only the driver of a native language does that.

Use this module as the entry point of your browser bundler. Call
`explainSecrets` with a manifest and the TOML text of the map for each authority.

<!-- example: source bindings/wasm/examples/secret/secrets.mjs -->

[Rules and limits](../protocol/docs/secrets.md)

## Decode a saved timing response

Use this module as the entry point of your browser bundler. Select the
[sample rule stats JSON](../../fixtures/profiler/rule-timing.json), or supply a
saved stats body for the rule path in the script.

`RuleTiming.parse` reads the original text, because `JSON.parse` loses digits of
large counters. Event counters are `bigint` values. A counter that is not in the
response is `null`. The browser decodes the file locally.

<!-- example: source bindings/wasm/examples/profile/timing.mjs -->

## Read a topology snapshot

This example reads a browser `File` that contains an SCF, UCS or QKView. You
must give the format as `scf`, `ucs` or `qkview`. Decrypt the bytes of a UCS
before you pass them.

`NativeDrivers.addArchive` takes the bytes, and `NativeAdaptor.open` opens an adaptor
over them. `NativeDevice.loadView` loads objects by kind or by key and follows the
links that you name. `loadedView` copies the result into the same `View` as in the
[Node.js guide](../js/README.md#open-an-adaptor), which stays usable after you free the
native view.

- A field has a `state`. Test it before you read the value. A field that the archive
  does not state is not `known`, and an explicit empty list is an empty list.
- The members of a pool are the `parts` of the pool.
- `MonitorPolicy.parse` gives the mode, the quorum and the qualified monitor paths of
  the field `monitor`.
- The native classes throw the JSON record of an error as a string. Its `code`, `class`
  and `message` are those of the [taxonomy](../../docs/design/errors.md#one-taxonomy).

<!-- example: source bindings/wasm/examples/adaptor/archive.mjs -->

Save the module as `archive.mjs`. Use this page as the entry point of the
bundler. The `archive-objects.scf` example has `/Tenant/App/checkout`.

<!-- example: source bindings/wasm/examples/adaptor/archive.html -->

## Inspect configured TLS findings

Use `certificateFindings(view)` and `sslProfileFindings(view)` from
`bigip-control-wasm/browser` on a retained archive view or on a pinned REST
inventory snapshot. For the latter, include certificate detail fields and the
profiles, their parents and custom cipher groups and rules when capturing the
inventory.

```javascript
import { certificateFindings, sslProfileFindings } from "bigip-control-wasm/browser";

let report, profiles;
try {
  // Get the facts about the certificates and the SSL profiles from the snapshot.
  report = certificateFindings(snapshot);
  profiles = sslProfileFindings(snapshot);
} finally {
  // The two results are plain objects, so you can release the snapshot.
  snapshot.free();
}
console.log(report.certificates, report.unread, profiles);
```

Both results own their data. Expiry is signed Unix nanoseconds as `bigint`.
An unresolved field is `null` and an empty group list means the profile has
no active post-quantum group. The browser projection operates on the
recorded view. Handshake evidence remains a separate input.

## Read configured certificate expiry

Use the native archive device to load the certificate file kind, then copy
expiry evidence through the typed browser entry point.

```javascript
import { certificateExpiryInventory } from "bigip-control-wasm/browser";

// Load the certificate files. A file that the library cannot read stays in the list.
const view = device.loadView("sys/file/ssl-cert", [], "[]", true, true);
let inventory;
try {
  // The inventory is a plain object, so you can release the view.
  inventory = certificateExpiryInventory(view);
} finally {
  view.free();
}
// Show the time at which each file expires, or the reason that there is no time.
for (const file of inventory.files) {
  console.log(file.key.name, file.state === "expires" ? file.expiresUnixNs : file.state);
}
```

The optional last argument lets the load retain kind refusals. Check
`inventory.complete` and `inventory.refusal` before using the report as a complete
list. Saved configurations may identify a certificate file without recording
its expiry. You can also pass a pinned REST inventory snapshot that includes
`sys/file/ssl-cert` and the `expiration-date` field. That snapshot reports the
observations it holds without claiming whole-kind coverage. Neither projection
makes a device request.
Verification of the leaf served by a listener needs fresh TLS evidence.

## Read saved device statistics

Use configuration bytes and saved tmstat segments from the same device. `NativeDevice.loadView`
retains the configuration for the join. `view.document()` gives the same JSON as `device.load`.
Add each segment in merge order, then use `readSavedStatistics` to read a catalogue kind. The
result includes exact `bigint` counters and diagnostics for rows the view could not identify.
Time and counter epoch are `null` when the saved inputs do not establish them.

```js
import init, { NativeAdaptor, NativeDrivers, SavedTmstat, useBrowserClock } from "bigip-control-wasm";
import { readSavedStatistics } from "bigip-control-wasm/browser";

// Start the WebAssembly module, and let it read the time of the browser.
await init();
useBrowserClock();

// Open the archive as a device, and load its virtual servers.
const drivers = new NativeDrivers();
drivers.addArchive("east", "east.scf", configurationBytes);
const adaptor = NativeAdaptor.open(drivers);
const device = adaptor.device("east");
const view = device.loadView("ltm/virtual", [], "[]", false);

// Add each saved file of statistics to one set.
const segments = new SavedTmstat();
try {
  for (const file of savedSegmentFiles) {
    segments.addSegment(file.name, new Uint8Array(await file.arrayBuffer()));
  }
  const facet = readSavedStatistics(view, "ltm/virtual", segments);
  console.log(facet.samples, facet.unjoined);
} finally {
  segments.free();
  view.free();
  device.free();
  adaptor.free();
  drivers.free();
}
```

## Preview and rehearse an estate or plan a canary

Install the WebAssembly package from the bundle with
`npm install /path/to/wasm-package.tgz`. Save the two files below as
`estate.mjs` and `index.html`. Run `npx vite` from that directory and open the
local address that it prints.

Select the [checkout estate fixture](../../fixtures/estate/checkout-rehearsal.json)
and **Rehearse a publication failure**. The browser reads the fixture
file and initialises Wasm asynchronously. Once initialised, the fixture
methods are synchronous. Follow the
[checkout timeline](../../docs/design/checkout-workload.md#checkout-timeline)
to see the LTM and DNS keys in the shared deployment.

After initialising the module and reading `fixture`, this excerpt checks
the rollback in memory:

<a id="check-the-browser-outcome"></a>

<!-- example-links: dynamic-browser-estate -->

```javascript
const estate = new EstateFixture(fixture.manifest, {
  observed: fixture.observed,
  reject: fixture.manifest.publication,
});
if (!estate.check().ready) throw new Error("fixture has a blocker");
const outcome = estate.rehearse();
console.log(outcome.mode, outcome.pending.length);
```

Expect `rolled_back 0`. The report has a refused Wide IP write and five
successful restorations in reverse order. The fixture makes no device
connection. Run the [browser page](examples/estate/estate.html) with its
[complete module](examples/estate/estate.mjs) to inspect the receipts.

[Rehearse the fixture in the browser](../../wasm-api/classes/EstateFixture.html#rehearse).

<a id="browser-checkout-fixture-diagram"></a>

![The browser fixture restores five LTM and DNS objects after the Wide IP write is refused.](examples/estate.svg)

Select the [two-site release document](../../fixtures/estate/checkout-two-site-release.json)
and then **Plan a canary release**. The first stage sends 500 basis points of
east traffic to green. The next stage promotes the two sites.

![The browser plans an east canary followed by promotion at both sites.](examples/canary.svg)

<!-- example: source bindings/wasm/examples/estate/estate.mjs -->

<!-- example: source bindings/wasm/examples/estate/estate.html -->

## Import native HTTP probe evidence

The browser accepts a receipt from an independently trusted host. The host
makes the TCP or QUIC connection and verifies the certificate. The SDK
checks the returned fields locally in Wasm against the exact target, method,
scope, peer, protocol, trust settings, and timing that the caller reviewed.

```javascript
import init, { invoke } from "bigip-control-wasm";
import { importHTTPProbeEvidence, readHostedHTTPProbe, useModule } from "bigip-control-wasm/browser";

await init();
useModule(invoke);

// Name the one request that a person approved: the address, the name, the place and the time.
const selection = {
  target: {
    endpoint: "192.0.2.42:443",
    authority: "shop.example",
    resource: "/health",
    httpHost: null,
    vantage: "edge-west",
    scopeRevision: "shop-v3",
    protocol: "HTTP/3",
    method: "HEAD",
  },
  trust: { mode: "tls", rootsSHA256: null },
  timeoutMs: 3000,
  notBeforeUnixNs: approvedStartNs,
  notAfterUnixNs: approvedEndNs,
};

// Your host sends the request. The library compares the reply with the selection.
const live = await readHostedHTTPProbe(selection, enrolledHostProbe, signal);
// The same rules apply to a receipt that you saved before.
const saved = importHTTPProbeEvidence(selection, savedReceipt);
console.log(live.status, saved.observedProtocol);
```

Use a host channel that authenticates the collector and authorizes the target
and vantage before dispatch. The callback runs once and receives the
reviewed selection and optional abort signal. Cancellation discards a late
receipt. The host must handle any cancellation of its own work.

The start window is inclusive and uses the authorized host's wall clock.
The receipt carries exact Unix and elapsed nanoseconds as decimal strings.
The result exposes them as `bigint`. Set `rootsSHA256` to the independently
reviewed private root-set fingerprint in hexadecimal, or to `null` for the
public Web PKI bundle. A `leafSHA256` pin can also be required. The browser
uses the host's trust observation and does not perform certificate validation
or recover peer or ALPN details through browser fetch.

A 302 or 503 is valid response evidence. Imported headers must match the
native allowlist and size limits. The Wasm verifier makes no network requests.
The Node host can export a JSON-safe receipt with
[`httpProbeReceipt`](../js/README.md#probe-an-application-over-http).

## Verify a fleet TLS rollout

After initialising Wasm and calling `useModule`, pass the approved rollout,
configuration inventory and independent handshake receipts to
`verifyTLSRollout`. Use a physical member and selection route for each
listener. For a test without SNI, use `selector: "default-profile"` and omit
`serverName`, while still supplying the reviewed verification name.
Use `bigint` for whole Unix seconds and for the maximum evidence age.

```javascript
import { verifyTLSRollout } from "bigip-control-wasm/browser";

const report = verifyTLSRollout(request, inventory, proofs, nowUnixSeconds);
const heldPaths = report.selections.filter(row => row.status !== "verified");
```

Check `report.complete` before completing the rollout. A matching configured
leaf can still produce `wrong-served-leaf` when a listener serves a fallback.
Inspect `scopeHolds` for fleet-wide reasons and `selections` for evidence status
in approved path order. The browser evaluates the supplied receipts without
network access. Collect current device configuration and independent handshake
evidence through an appropriate connected host.

[Versioned TLS evidence operation](../protocol/docs/tls-verify-rollout.md).

## Read an encrypted UCS receipt from a host

Use `readHostedEncryptedUCS` with an authenticated callback to an enrolled
native host. The host checks authorization, streams the archive into private
storage with the [native SDK](../../docs/design/api/adaptor.md#stream-a-verified-encrypted-ucs)
and associates the completed receipt with the exact request. Keep the UCS and
device credentials on the host.

```js
import { readHostedEncryptedUCS } from "bigip-control-wasm/browser";

const evidence = await readHostedEncryptedUCS({
  authority, requestId, request: reviewedArchive, maxBytes: archiveBudget,
}, requestReceiptFromEnrolledHost, signal);
console.log(evidence.size, evidence.sha256);
```

The callback receives a frozen review with the size and limit encoded as base-10
strings. It returns a `HostedEncryptedUCSReceipt` with `version: 1`, the same
`authority`, `requestId` and archive `name`, and the SDK `receipt` with its
`size` encoded as a base-10 string. The browser checks the request, archive,
physical member, build, size and digest independently against the review.
It returns immutable metadata with a `bigint` size. Use
`importEncryptedUCSReceipt` when an authenticated receipt has already arrived.

Use a new request ID for each transfer that needs distinct evidence. Receipt
authenticity comes from the caller's authenticated host channel. Aborting
ends the browser wait and passes the signal to the host. The host reports
its own completion or cancellation and retains custody of staged bytes.

## API reference

- [Module initialisation](#big-ip-browser-webassembly)
- [invoke](docs/invoke.md)
- [Operations and error codes](../protocol/docs/README.md)

## Read audit and LTM log evidence

Give the reader bytes from a trusted host that has verified the device and
opened its log stream. Initialize the Wasm module and pass it explicitly to
the browser helper.

```javascript
import init, * as wasm from "bigip-control-wasm";
import { openLogReader } from "bigip-control-wasm/browser";

await init();
// Name the log and the device that it comes from.
const logs = openLogReader({
  source: "ltm",
  authority: "site",
  member: "machineId:lab",
  version: "21.1.0.4",
  build: "0.0.3",
}, wasm);

try {
  // Give the next part of the log. The reader keeps a line that is not complete.
  const batch = logs.push(chunk, Date.now());
  console.log(batch.origin, batch.evidence);
} finally {
  logs.close();
}
```

Each chunk can contain up to 16 KiB of newline-framed log input. After the host
reports a connection loss or rotation gap, call `logs.interrupted(receivedAtMs)`
before resuming at a fresh record. The browser decodes evidence locally.
The host manages transport, source authorization, and reconciliation after a gap.


## Read RRD history

Use `decodeRrdHistory` to chart a saved `rrdtool fetch … AVERAGE` response
locally. The decoder uses the same bounded Rust parser as the native driver.
The caller supplies the dataset and absolute window. Saved text provides no
verified appliance identity or collection time.

```javascript
import init, { invoke, useBrowserClock } from "bigip-control-wasm";
import { decodeRrdHistory, useModule } from "bigip-control-wasm/browser";

await init();
useBrowserClock();
useModule(invoke);
// Ask for ten minutes of memory use, with one value for each minute.
const query = {
  dataset: "memory",
  start: new Date("2026-12-29T07:00:00Z"),
  end: new Date("2026-12-29T07:10:00Z"),
  resolutionSeconds: 60,
};
// Read the file that the user saved. Nothing connects to a device.
if (savedFile.size > 32 * 1024) throw new RangeError("RRD export exceeds 32 KiB");
const history = decodeRrdHistory(query, await savedFile.text());
```

Use `readHostedRrdHistory(query, expectedDevice, reader, signal)` for a live
read through an application-managed trusted host. The `reader` callback
receives the selected window, expected physical member and running build, and
the optional `AbortSignal`. It returns an `RrdSample` with `Date` fields.
A Node host can use its in-process `RestDriver.rrdHistory` for the approved
device. Authenticate the caller and resolve the authorised driver on the
host. Keep appliance credentials there. If the callback crosses HTTP, use an
authenticated origin and revive the dates before returning the sample.

The helper verifies the returned member, build, window, columns and rows
before publishing a copy. Cancellation discards a late result. The host
handles cancellation of its device request. The browser package makes no
requests on its own and has no appliance-shell entry point. Unknown readings
are `null`. The requested resolution and observed archive cadence are separate
fields.

## Import original RRD files

Import an original database image and its evidence from an application-managed
trusted host. Use an expected origin from the application's estate definition
and current authenticated member information. It includes the authority,
physical member, running version and build, and boot identifier. The host
supplies observations from before and after the snapshot, the original
binary bytes, and the snapshot receipt.

```javascript
import init, { invoke, verifyRrdArchive } from "bigip-control-wasm";
import { importRrdArchive, readHostedRrdArchive, useModule } from "bigip-control-wasm/browser";

await init();
useModule(invoke, { verifyRrdArchive });
const request = { dataset: "cpu", maxBytes: 2 * 1024 * 1024 };

// For a saved trusted-host capture already held by the application.
const archive = importRrdArchive(request, expectedOrigin, savedCapture);

// For a current capture from the application's own authenticated host.
const live = await readHostedRrdArchive(request, expectedOrigin, snapshotReader, signal);
```

The `snapshotReader` receives the frozen request, expected origin and optional
abort signal. Return `{ before, after, receipt, data }`. The three source
identities, including `receipt.origin`, must match the selected origin.
The receipt names the dataset, consistency method, byte length and SHA-256.
Return an unshared `Uint8Array` for `data` and enforce the byte ceiling on
the host **before** transferring the image to the browser. The host must
authenticate the caller, use the authorised physical appliance and establish
an immutable or writer-coordinated snapshot. Keep appliance credentials there.

Wasm verifies the original bytes with the Rust snapshot verifier, including
the header, size and digest. The result owns a fresh binary array. The
verification checks the host evidence against the selected origin and bytes.
Appliance authentication and writer coordination are the host's responsibility.
The helper makes no requests on its own. Aborting discards late captures,
and the host owns cancellation of any acquisition it has started.

## Refresh selected inventory collections

On an existing `BrowserRestDriver`, call
`driver.inventorySet(requests, NativeInventorySet, options)` to use the same
verified member and origin as its other scoped reads.

Use `BrowserInventorySet` for bounded, read-only iControl REST projections.
Provide the management HTTPS origin and the expected physical member and
software build from a trusted source. The browser must trust the origin's
certificate, and the origin must allow the page's requests and authentication
headers under CORS. Each request goes from the browser to the configured
origin. The helper sends no telemetry.

```javascript
import init, { NativeInventorySet } from "bigip-control-wasm";
import { BrowserInventorySet, inventoryRows } from "bigip-control-wasm/browser";

await init();
// Name the two groups of objects, and read them.
const pools = { kind: "ltm/pool", partition: "Common" };
const listeners = { kind: "ltm/virtual", partition: "Common" };
const set = await BrowserInventorySet.open(NativeInventorySet, managementOrigin, expectedMember, [
  { authority: "site", ...pools, fields: ["description"] },
  { authority: "site", ...listeners, fields: ["default-pool"] },
], { token, signal });

try {
  // Read only the pools again, and take a snapshot.
  await set.refresh([pools], { signal });
  const snapshot = set.snapshot();
  try {
    // Show the first 50 pools, and the time at which the virtual servers were read.
    const scan = snapshot.scan(pools.kind, pools.partition);
    try {
      const page = scan.page(50);
      try {
        console.log(inventoryRows(page), set.projection(listeners).readAtMilliseconds);
      } finally {
        page.free();
      }
    } finally {
      scan.free();
    }
  } finally {
    snapshot.free();
  }
} finally {
  set.close();
}
```

A batch publishes one revision after every scope succeeds. Duplicate scopes
are read once. An empty selection makes no request. While a refresh is pending,
local readers can still use the current revision. Failure and cancellation
keep that revision. [Searches](docs/archive-observation.md#search-the-pinned-observations),
scans and cursors remain tied to their original snapshot. After a successful
refresh, take a new snapshot to search the updated observations. Each
projection records its own read time.
Observations report objects visible to the authenticated account.

The low-level Wasm API accepts a carrier callback for managed environments
that already provide a trusted HTTPS exchange. It receives only origin-relative
GET targets and an optional abort signal. Keep one authenticated origin, reject
redirects, enforce body limits before decoding, and pass the signal through to
the exchange. The packaged browser helper applies those controls automatically.

## Import native TCP connection evidence

A protected native tmsh carrier can read an exact client-side tuple, check a
floating traffic group, or verify a named listener and its virtual address.
Use `reviewTCPConnection` to prepare a JSON-safe review from your own inventory
and policy. It includes the physical member and running build, both endpoints
and explicit route domains, the required ownership checks, a vantage and scope
revision, and the inclusive window for the observation.

```ts
// Name the one connection that a person approved, with its virtual server and its time.
const review = reviewTCPConnection({
  expected: member,
  query: {
    client: Endpoint.parse("192.0.2.1%0:51000"),
    listener: Endpoint.parse("192.0.2.2%0:443"),
  },
  scope: { kind: "listener", listener: {
    virtualServer: "/Common/public-https",
    virtualAddress: "/Common/192.0.2.2",
  } },
  vantage: "production-east",
  scopeRevision: "checkout-42",
  notBeforeUnixNs,
  notAfterUnixNs,
});

// Your host reads the connection table. The library compares the reply with the review.
const sample = await readHostedTCPConnection(review, readFromAuthorizedHost, signal);
console.log(sample.result.match);
```

On the authorized Node.js host, use `driver.captureTCPConnection(review, options)`
to run the requested native read and return its receipt. Use
`importTCPConnectionEvidence(review, receipt)` for a stored receipt. The browser
performs the review and evidence checks in Wasm and makes no direct device
requests.

Authenticate the host and authorize the requested scope on that host. The
receipt is a record from that host. It binds the result to the reviewed scope,
time window, member and tuple. It does not declare which certificate selector
served a connection. An exact-only query can see a mirrored row. Use the
listener or owner scope when attribution depends on those native checks.
An ambiguous result preserves its count and never selects a backend.

## Import a verified TLS handshake

Prepare a review from the caller's configured TLS policy. Supply a literal
endpoint, the expected DNS verification name, SNI mode, native timeout,
vantage and scope revision. Pin the approved CA root-set SHA-256 digest.
When policy has an expected serving leaf, supply its SHA-256 digest too.
Use an inclusive start window expressed in the authorized host's wall clock.

```ts
// Name the one handshake that a person approved, with the certificate that it must give.
const review = reviewTLSHandshake({
  target: {
    endpoint: "192.0.2.2:443",
    verificationName: "checkout.example",
    sni: "send",
    timeoutMs: 3000,
    vantage: "support-east",
    scopeRevision: "checkout-42",
  },
  trustRootsSHA256,
  leafSHA256,
  notBeforeUnixNs,
  notAfterUnixNs,
});
// Your host does the handshake. The library compares the reply with the review.
const handshake = await readHostedTLSHandshake(review, collectFromAuthorizedHost, signal);
console.log(handshake.peer, handshake.target.sni);
```

On the authorized Node.js host, authorize the requested scope and call
`captureTLSHandshake(review, caPem)` with its approved public CA bundle.
The native SDK checks the root-set fingerprint before dialing, verifies the
chain and name on one fresh TLS socket, and closes it after capturing the
actual local and peer endpoints. It sends no application data.

The browser checks that the host receipt matches the review and that the
owned certificate bytes match the reported digest and any reviewed leaf pin.
Use `importTLSHandshakeEvidence` to check a stored receipt offline. The
caller authenticates the host and authorizes its vantage. For a shared address,
use independently collected member and selector evidence for fleet rollout
verification.

## Attribute a verified TLS socket to a listener

Use a listener review when you need both certificate evidence and proof
of the native virtual and virtual-address binding. Supply the intended
physical member and build, route domain, and exact listener paths.
For a floating address, include the reviewed traffic group, local CM name
and complete peer set.

```ts
// Connect the approved handshake with one virtual server of one device.
const attribution = reviewTLSListener({
  handshake: handshakeReview,
  expected: member,
  routeDomain: 7,
  listener: {
    virtualServer: "/Common/checkout-example",
    virtualAddress: "/Common/checkout-example-ip",
  },
});
// Your host does the handshake and reads the connection table. Show the device and the pool
// member.
const evidence = await readHostedTLSListener(attribution, collectFromAuthorizedHost, signal);
console.log(evidence.sample.device.member, evidence.sample.result.connection.origin);
```

The authorized Node.js host calls
`driver.captureTLSListener(attribution, caPem, { credentials, signal })`
using a protected management carrier. The SDK keeps the verified socket
open while it brackets the exact client-side tuple with fresh member,
listener and ownership checks. It holds on absent or ambiguous rows.
The management reads share the socket deadline and caller cancellation.

The browser checks that the returned row belongs to the reviewed member,
listener and route domain, and that its client-side endpoints match the
verified socket's local and peer addresses. `importTLSListenerEvidence`
checks a saved receipt offline. Authenticate the collector separately.
Certificate-selector attribution on shared endpoints remains a separate
step for fleet rollout verification.

## Find workload associations

Use `AssociationEstate` to look up relationships between workloads and
authority-qualified BIG-IP objects. Each source supplies its own revision,
coverage and ambiguous candidates. An empty complete source means it found no
relationships in its scope. An empty source list means no source supplied evidence.
Relationships grant no management rights.

Supply the initialized module’s association exports when registering the browser
helpers. The estate takes an explicit set of authorities; observations from
outside that set are refused.

```javascript
import init, { invoke, NativeAssociationIndex, verifyWorkloadAssociations } from "bigip-control-wasm";
import { AssociationEstate, objectKey, useModule } from "bigip-control-wasm/browser";

await init();
useModule(invoke, {
  workloadAssociations: { verify: verifyWorkloadAssociations, NativeAssociationIndex },
});

// Name the sites of the estate. This example connects to no device.
const estate = AssociationEstate.open(["east"]);
const checkout = { provider: "service-registry", name: "checkout" };
const object = {
  authority: "east",
  key: objectKey({ kind: "ltm/virtual", name: "/Common/checkout" }),
};
// Give the records of your register. Each record connects a workload with an object.
const index = estate.index([{
  source: "registry-snapshot",
  revision: "2026-12-27T09:00:00Z",
  associations: [{ workload: checkout, object }],
}]);
try {
  // Find the workloads that use this virtual server.
  const report = index.workloadAssociations({ by: "object", object });
  console.log(report.sources[0].associations[0].workload.name);
} finally {
  index.close();
}
```

For current evidence, call
`await estate.workloadAssociations({ by: "workload", workload: checkout }, resolver, signal)`.
Your resolver receives the exact selector and optional `AbortSignal`. It returns
only relationships for that endpoint. The SDK validates the answer locally and
discards answers arriving after cancellation. Your application supplies the
snapshot or runs the resolver and manages trust in its sources. These helpers
do not initiate a network connection or derive associations from an archive.
