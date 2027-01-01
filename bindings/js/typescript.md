# TypeScript guide

[Read-only archive drivers](../../reference/typescript/archive/index.html)

[Browse tmsh commands and topics](../../reference/typescript/tmsh/index.html).

[API and driver coverage](../coverage.md)

JavaScript and TypeScript use the same package, `bigip-control`. The
[Node.js manual](README.md) tells what each call does. This page tells what the compiler
knows, and it has each example as a TypeScript file.

Use TypeScript 5.9 or later, and set `module` to `NodeNext`, or to `Preserve` for a
bundler. The declarations come from the [TypeScript source](index.mts). Install
`@types/node` also, because the declarations use the types of Node.js. From version 22.18,
Node.js runs the `.mts` examples without a build.

The [driver composition example](README.md#compose-drivers-and-choose-read-freshness)
also runs as TypeScript. `load()` and `loadKept()` return `Promise<View>` from
the main entry and `View` from the sync entry. In both entries, a kept load
requires `maxAgeMilliseconds`.

The [scoped inventory refresh guide](README.md#refresh-selected-inventory-collections)
uses the same `InventoryScope`, `InventorySnapshot` and `RestInventory` types in
both entries. The main entry's `InventorySet.refresh` returns `Promise<void>`
and accepts an `AbortSignal`. The sync entry returns `void` and accepts a
timeout in milliseconds.

## Getting Started

[Run the same Node.js exercises](docs/getting-started.md) to inspect an archive
and TLS association, check a typed pool edit and inverse, and rehearse checkout
publication and rollback. The guide links the native types and explains
[which connected HTTPS and HA/GTM steps remain open](docs/getting-started.md#evidence-for-the-connected-workflows).

## Types of the objects

Each kind has a class, and each property has its type: a word, a number, a `Date`, or the
class of the object that a link leads to. An editor thus completes the full path:

```typescript
import type { View } from "bigip-control";
import { ProfileClientSsl, type Virtual } from "bigip-control/model/ltm";

/** Finds the certificates of a virtual server that end before a date. */
function ending(server: Virtual, limit: Date): string[] {
  const names: string[] = [];
  for (const profile of server.profiles.of(ProfileClientSsl)) {
    for (const { cert } of profile.certKeyChain.values()) {
      // The type of cert is FileSslCert | null, because an entry can have no certificate.
      if (cert?.notAfter && cert.notAfter < limit) names.push(cert.name);
    }
  }
  return names;
}
```

- A link that can lead to objects of more than one kind has a union as its type, such as
  `Snatpool | "automap" | null`. Test `kind`, or select one class with `of`.
- `Pool.keyOf(device, path)` gives a `Key<"ltm/pool">`. The compiler refuses it in
  `VirtualEdit` or `view.get(Virtual, key)`.
- `Pool.KIND` has the type `"ltm/pool"`, and `Pool.ACCESS` has the type `"manage"`, `"read"`
  or `"refer"`. `KindName` is the union of all kinds.
- A property is `null` if the field is not set. An integer is a `number`.

The compiler refuses each of these lines:

```typescript
// The catalogue has no kind with this name.
device.key("ltm/pol", "/Common/web");

// A pool has no field with this name.
new PoolEdit(tx, pool).set({ descripton: "Checkout" });

// BIG-IP does not have this word for the field.
new PoolEdit(tx, pool).set({ minUpMembersAction: "explode" });

// This link takes a pool, and the key is that of a virtual server.
new VirtualEdit(tx, virtual).set({ defaultPool: virtual });

// Only the device sets this field.
new VirtualEdit(tx, virtual).set({ fwActive: true });

// A secret is a token, and never text.
new ProfileClientSslEdit(tx, profile).set({ passphrase: "text" });

// To give a field its default value, use clear("description").
new PoolEdit(tx, pool).set({ description: null });

// A request ID with a misspelt name.
device.transaction({ requestID: "change-1" });
```

A program that gets the name of a kind at run time makes it a `KindName` with a cast. The
library then checks the name.

## Types of a change

```typescript
import { Adaptor, Connection, InDoubtError, RestDriver } from "bigip-control";
import { Pool, PoolEdit } from "bigip-control/model/ltm";

// Open one device. The declaration "await using" closes the adaptor at the end of the block.
await using adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.https("bigip.example:443", "admin")) }, {
  credentials: (authority, account) => vault.password(authority, account),
});
const device = adaptor.device("east-a");

// Prepare the change. An error in a name or in a type stops the build here.
await using tx = device.transaction({ requestId: "change-1" });
new PoolEdit(tx, Pool.keyOf(device, "/Common/web")).members.get("/Common/web1:80").set({ ratio: 5 });

// Read the device, and stop if something blocks the change.
await tx.load();
const preview = tx.preview();
if (!preview.ready) throw new AggregateError(preview.blockers, "the change is blocked");

try {
  // Send the change, and wait for a maximum of 30 seconds.
  await tx.commit({ signal: AbortSignal.timeout(30_000) });
} catch (error) {
  // The answer was lost, so the change can be on the device. Keep the ID of the run, and do not send again.
  if (error instanceof InDoubtError) console.error(error.run.id);
  else throw error;
}
```

- `Field` and `Value`, for a field by its name, are discriminated unions. Test `state`, then
  `type`.
- Each call that does I/O returns a `Promise`. Only the functions that you give
  can return a value or a `Promise`.
- `bigint` holds a 64-bit integer of the journal, such as `Claim.revision`, and a counter of a
  statistic. A property of a typed class is a `number`.
- `device.persistenceCount(query)` takes a discriminated `PersistenceQuery`
  and returns `Promise<PersistenceCount>`. The sync entry accepts the same
  query and returns `PersistenceCount` directly. Both preserve `records` as `bigint`.
- `device.statistics(view, kind)` returns `Promise<Statistics>`. The sync entry returns
  `Statistics` directly. Integer samples are `bigint`, and `StatisticObject` keeps the full
  parent key for a part. `TmctlDriver` can join the ordered list of native drivers.
- `device.adopt` takes `AdoptOptions` and gives `readonly Claim[]`.
  `device.claims` gives a `Promise` of `readonly (Claim | null)[]`. `device.transaction` takes
  `TransactionOptions`, with `owner`.
- `Preview` is a union. After `if (preview.ready)`, it is a `ReadyPreview` with
  no blockers and no requirements. `Outcome` is a union on `state` and
  `committed`, and `attempt` is a `string` only after a commit. Both states mean
  that the device has the values: a failure is always an error. Both are types only, so there is
  no `instanceof Preview`.
- `RunState`, `ErrorKind`, `ErrorClass`, `Delivery` and `RetryAdvice` are closed
  unions. A `switch` on one of them can end with `satisfies never`.
- `LoadOptions` has `kind` or `keys`, and not both.
- Each option also accepts `undefined`, for `exactOptionalPropertyTypes`.

`isBigipError` narrows an `unknown` to `AnyBigipError`, the union of all the
classes of the [taxonomy](../../docs/design/errors.md#one-taxonomy). Test `kind`
first. An error in doubt keeps the `class` of its last try, so
`class === "unavailable"` alone does not say that a new try is safe:

```typescript
/** Tells what to do after an error. The compiler makes sure that each kind has an answer. */
function advice(error: AnyBigipError): string {
  switch (error.kind) {
    case "in-doubt": return `ask ${error.run.id} later`;
    case "partial": return `${error.outcomes.length} items`;
    case "lost-race": return `lost to ${error.winner}`;
    case "error": break;
    default: return error satisfies never;
  }
  return error.class === "refused" ? `refused at ${error.step}` : error.code;
}
```

`tx.findRun()` and `adaptor.runForRequest(id)` give `Promise<Run | null>`. The
Node.js guide shows how to [continue after a crash](README.md#continue-after-a-crash).

`Readiness` of `device.baseline` is a union: after `if (r.configurationReady)`,
`r.mcpPhase` is `"running"`. `baseline.network("ntp")` gives only the lists of
NTP, and `NetworkChange` does not mix the lists of the two services. The Node.js
guide shows how to [set up a device](README.md#set-up-a-device).

### Types of a workload

`device.workloads` gives a `Draft`, and `Transaction` extends it with the edits.
`defineWorkload` gives each component the fields, the links and the entries of its
`kind`. The names are those of the document, so the same object is valid YAML:

```typescript
import { defineWorkload } from "bigip-control";

// Describe the application. The kind of each component gives the types of its fields.
const shop = defineWorkload({
  version: 1, application: "shop", owner: "payments",
  components: {
    listener: {
      kind: "ltm/virtual", role: "edge", name: "/Common/shop",
      spec: { destination: "192.0.2.10:443", snat: "automap", profiles: { "/Common/http": {} } },
      // This link takes only a pool of the same document.
      uses: { "default-pool": "service" },
    },
    service: {
      kind: "ltm/pool", role: "edge", name: "/Common/shop_pool",
      spec: { "load-balancing-mode": "ratio-member", members: { "/Common/app:80": { ratio: 3 } } },
    },
  },
});

// The placement needs the role "edge", because the document uses it.
const draft = device.workloads.native(shop, { placement: { edge: "east-a" }, requestId: "change-2" });
```

The compiler refuses each of these components:

```typescript
// This link takes a pool, and "listener" is a virtual server.
listener: { kind: "ltm/virtual", uses: { "default-pool": "listener" } },

// A virtual server has no field with this name.
listener: { kind: "ltm/virtual", spec: { destinaton: "192.0.2.10:443" } },

// A member of a pool has a full path.
service: { kind: "ltm/pool", spec: { members: { "app:80": {} } } },

// A secret is a token, and never text.
tls: { kind: "ltm/profile/client-ssl", spec: { passphrase: "text" } },

// A document can only borrow a VLAN.
internal: { kind: "net/vlan", name: "/Common/internal" },
```

- The types come from the rules of the core that checks the document. The core also
  checks what a type cannot tell, such as the range of a number.
- `{ dimension: "site" }` and `for_each` take only a dimension of the document.
- `ComponentSpec<"ltm/pool">` and `ComponentUses<"ltm/pool">` are the types of the fields and
  the links of one kind, and `Component<"ltm/pool">` is one component. Use them in a function
  that makes a part of a document.
- If the kind is a `string` that only the run time knows, the core checks the fields.
- `declared` and `onboardingPreview` also take the result of `parse` from
  [`bigip-control/document`](README.md#read-an-as3-fast-or-do-document), and refuse a document of another engine.

`OnboardingFieldChange` is a union on `effect`. Only `"unclear"` has a `reason`, and a
`"secret"` has null for `now` and `after`.

`ObjectStatus` is a union on `state`. Only `"unknown"` has a `noStatus` that is
not null. The Node.js guide shows how to [deploy a workload](README.md#deploy-a-workload).

The sync entry is `bigip-control/sync`, with the declarations in
[sync/index.mts](sync/index.mts). Its types accept only a sync driver and a
sync resolver, so an `async` function does not compile. `using` closes an
adaptor or a transaction.

The [raw operations](README.md#raw-operations-of-a-driver) of a driver take
`DriverOptions`. In the sync entry, they take `SyncDriverOptions`.

A resolver of secrets implements `SecretResolver`, or is a `SecretResolverFunction`:

```typescript
import type { SecretLookup, SecretResolver } from "bigip-control";

/** Gives the secrets of Vault to the library. */
class VaultSecretResolver implements SecretResolver {
  readonly #address: string;
  readonly #token: string;

  constructor(address: string, token: string) { this.#address = address; this.#token = token; }

  async resolve({ location, version }: SecretLookup): Promise<string | null> {
    // The location of a token has the path and the field, for example "shop/probe#password".
    const [path, field] = location.split("#");

    // Ask for the version of the token. Version 0 is the newest one.
    const answer = await fetch(`${this.#address}/v1/secret/data/${path}?version=${version ?? 0}`, {
      headers: { "X-Vault-Token": this.#token }, signal: AbortSignal.timeout(10_000),
    });

    // Return null if Vault does not have the secret. Each other failure is an error.
    if (answer.status === 404) return null;
    if (!answer.ok) throw new Error(`Vault answered ${answer.status}`);
    const { data } = await answer.json() as { data: { data: Record<string, string> } };
    return data.data[field] ?? null;
  }
}
```

## Types of a document

A document of AS3, FAST or DO has types in two directions. A class such as `as3.Pool` is for a
read. An interface such as `as3.PoolJson` is for a document that your program writes:

```typescript
import * as as3 from "bigip-control/document/as3";

// The compiler checks each name and each word, and the editor completes them.
const pool = {
  class: "Pool",
  loadBalancingMode: "least-connections-member",
  members: [{ servicePort: 8080, serverAddresses: ["198.51.100.1"] }],
} satisfies as3.PoolJson;

/** The text that a monitor waits for. The word in monitorType selects the class. */
function expected(monitor: as3.AnyMonitor): string | null {
  return monitor.monitorType === "http" ? monitor.receive : null;
}
```

- Use `satisfies`, not a type annotation. It keeps the exact type, so `parse(declaration).root`
  has the class of your document.
- A text or a JSON import gives the union of all roots. Test it with `instanceof as3.Adc`.
- `AnyMonitor` is the union of the variants. It exists if the engine gives a complete set of
  words. For an open set, such as the templates of FAST, use `instanceof`.
- The interfaces take only the preferred form. DO also accepts `"4094"` for a number, and `parse`
  reads it, but `VlanJson` asks for a number or a pointer.

## Stream a verified encrypted UCS

`EncryptedUCSRequest` holds the reviewed device identity, archive basename,
size and digest. `UCSStaging` accepts full `Uint8Array` parts and can flush
synchronously or asynchronously. Use `UCSStaging<void | undefined>` for the
sync entry. `EncryptedUCSReceipt.size` is a `bigint`.

```ts
import type { Device, EncryptedUCSReceipt, EncryptedUCSRequest, UCSStaging } from "bigip-control";

export function stage(device: Device, request: EncryptedUCSRequest,
  output: UCSStaging, maxBytes: bigint): Promise<EncryptedUCSReceipt> {
  return device.downloadEncryptedUCS(request, output, { maxBytes });
}
```

See the [Node staging example](README.md#stream-a-verified-encrypted-ucs).

## Examples

Run each program from the repository root. Each section has a link to its explanation in
the Node.js manual, with the settings that the program needs.

### Go from a virtual server to its certificate

[What the program does](README.md#go-from-a-virtual-server-to-its-certificate)

```sh
node bindings/js/examples/adaptor/certificate_path.mts fixtures/tls-path/backup.ucs /Shop/checkout
```

<!-- example: source bindings/js/examples/adaptor/certificate_path.mts -->

### Typed estate deployment

[Fixture and connected rules](README.md#rehearse-an-estate)
· [Checkout timeline](../../docs/design/checkout-workload.md#checkout-timeline)

The [complete TypeScript program](examples/estate/estate.mts) checks that
each desired resource has object configuration. It converts the saved
site field `dns_member` to the typed manifest field `dnsMember`. The
result of the synchronous rehearsal is a
`DeploymentOutcome`:

<a id="check-the-typed-outcome"></a>

<!-- example-links: dynamic-typescript-estate -->

```typescript
import type { DeploymentOutcome, EstateFixture } from "bigip-control";

function checkedRehearsal(estate: EstateFixture): DeploymentOutcome {
  // Make sure that nothing blocks the deployment.
  const report = estate.check();
  if (!report.ready) throw new Error(report.blockers.map(item => item.reason).join("\n"));
  // Do the deployment on devices in memory. This estate has a fault, so the library puts each
  // object back.
  const outcome = estate.rehearse();
  if (outcome.mode !== "rolled_back" || outcome.pending.length) {
    throw new Error("expected a completed rollback");
  }
  return outcome;
}
```

Run the complete program with the shared checkout fixture. Expect
`rolled_back` followed by the six attempted writes and five
restorations. Use `write.object.authority` and `write.object.path` to
identify each participant and resource.

```sh
node bindings/js/examples/estate/estate.mts fixtures/estate/checkout-rehearsal.json rollback
```

<!-- example: source bindings/js/examples/estate/estate.mts -->

[Rehearse the fixture](../../typescript-api/classes/EstateFixture.html#rehearse) with typed inputs.

<a id="typed-checkout-fixture-diagram"></a>

![The TypeScript estate applies LTM resources before DNS publication and compensates in reverse order.](examples/typescript-estate.svg)

### Parse a destination

[What the program does](README.md#parse-a-destination)

```sh
node bindings/js/examples/model/endpoint.mts
```

<!-- example: source bindings/js/examples/model/endpoint.mts -->

### Read an AS3 declaration

[What the program does](README.md#read-an-as3-fast-or-do-document)

```sh
node bindings/js/examples/document/as3.mts
```

<!-- example: source bindings/js/examples/document/as3.mts -->

### Read a Declarative Onboarding document as native objects

[What the program does](README.md#read-a-declarative-onboarding-document-as-native-objects)

```sh
node bindings/js/examples/document/onboarding.mts
```

<!-- example: source bindings/js/examples/document/onboarding.mts -->

### Read a pool monitor policy

[What the program does](README.md#read-a-pool-monitor-policy)

```sh
node bindings/js/examples/adaptor/monitor_policy.mts
```

<!-- example: source bindings/js/examples/adaptor/monitor_policy.mts -->

### Inspect virtual-server routes

[What the program does](README.md#inspect-virtual-server-routes)

```sh
node bindings/js/examples/driver/rest.mts /Common/checkout
```

<!-- example: source bindings/js/examples/driver/rest.mts -->

### Read a topology snapshot

[What the program does](README.md#read-a-topology-snapshot)

```sh
node bindings/js/examples/adaptor/archive.mts scf fixtures/archive-objects.scf
```

<!-- example: source bindings/js/examples/adaptor/archive.mts -->

### Read managed objects over SSH

[What the program does](README.md#read-managed-objects-over-ssh)

```sh
node bindings/js/examples/driver/tmsh.mts /Common/checkout
```

<!-- example: source bindings/js/examples/driver/tmsh.mts -->

### Preview a REST request target

[What the program does](README.md#preview-a-rest-request-target)

```sh
node bindings/js/examples/driver/rest_target.mts
```

<!-- example: source bindings/js/examples/driver/rest_target.mts -->

### Decode a saved timing response

[What the program does](README.md#decode-a-saved-timing-response)

```sh
node bindings/js/examples/profile/timing.mts /Common/checkout fixtures/profiler/rule-timing.json
```

<!-- example: source bindings/js/examples/profile/timing.mts -->

### Sample timing from a connected rule

[What the program does](README.md#sample-timing-from-a-connected-rule)

```sh
node bindings/js/examples/profile/sample_timing.mts /Common/checkout
```

<!-- example: source bindings/js/examples/profile/sample_timing.mts -->

### Sample a connection table

[What the program does](README.md#sample-a-connection-table)

```sh
node bindings/js/examples/profile/sample_connections.mts 19960
```

<!-- example: source bindings/js/examples/profile/sample_connections.mts -->

### Plan a declared application

[What the program does](README.md#plan-a-declared-application)

```sh
node bindings/js/examples/driver/declared.mts /Common/shop
```

<!-- example: source bindings/js/examples/driver/declared.mts -->

### Use secrets

[What the program does](README.md#use-secrets)

```sh
node bindings/js/examples/secret/write_secret.mts "ltm monitor http" /Common/probe password checkout-probe
```

<!-- example: source bindings/js/examples/secret/write_secret.mts -->

### Make sure that an agent can supply the secrets

[What the program does](README.md#use-secrets)

```sh
node bindings/js/examples/secret/secrets.mts agent.toml manifest.json
```

<!-- example: source bindings/js/examples/secret/secrets.mts -->

### Use any tmsh component

[What the program does](README.md#use-any-tmsh-component)

```sh
node bindings/js/examples/driver/tmsh_change.mts /Common/web "Web service"
```

<!-- example: source bindings/js/examples/driver/tmsh_change.mts -->

### Write your own exchange

[What the program does](README.md#write-your-own-exchange)

```sh
node bindings/js/examples/transport/driver.mts /Common/backend /Common/probe checkout-probe
```

<!-- example: source bindings/js/examples/transport/driver.mts -->

### Read a pool's configured members

[What the program does](README.md#read-a-pools-configured-members)

```sh
node bindings/js/examples/adaptor/pool_members.mts /Tenant/Apps/backend
```

<!-- example: source bindings/js/examples/adaptor/pool_members.mts -->

### Read TCP monitor timing

[What the program does](README.md#read-tcp-monitor-timing)

```sh
node bindings/js/examples/adaptor/monitor_timing.mts /Common/tcp-check
```

<!-- example: source bindings/js/examples/adaptor/monitor_timing.mts -->

### Read a virtual server's configuration

[What the program does](README.md#read-a-virtual-servers-configuration)

```sh
node bindings/js/examples/adaptor/virtual_configuration.mts /Common/frontend
```

<!-- example: source bindings/js/examples/adaptor/virtual_configuration.mts -->

### Inspect a catalogue route

[What the program does](README.md#inspect-a-catalogue-route)

```sh
node bindings/js/examples/driver/inspect_rest.mts GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

<!-- example: source bindings/js/examples/driver/inspect_rest.mts -->

[Browse iControl REST routes and their methods](../../reference/typescript/rest/index.html).

## API reference

- [Planning inputs and profiling types](docs/typescript/operation-types.md)

- [`ObjectId`](docs/typescript/adaptor/object-id.md)

For a tool that speaks the binding protocol:

- [`bigip-control/protocol`](docs/typescript/protocol.md)
- [`MonitorPolicyFields`](docs/typescript/adaptor/monitor-policy.md)
- [`PlanStep`](docs/typescript/estate/plan-step.md)
- [`PreviewStep`](docs/typescript/estate/preview-step.md)
- [`WeightedTarget`](docs/typescript/application/weighted-target.md)
- [`ApplicationPlan`](docs/typescript/application/application-plan.md)
- [`ReplayInput`](docs/typescript/profile/replay-input.md)
- [`Replay`](docs/typescript/profile/replay.md)


## Project a running REST collection

```typescript
const snapshot = await driver.inventory({
  authority: "site",
  kind: "ltm/monitor/http",
  partition: "Common",
  fields: ["interval"],
  pageSize: 100,
  maxRows: 1000,
}, { signal });
```

The Node.js driver returns copied observations and records the verified
member, build, version and capture time. An object generation is a
`bigint`. The sync entry exposes the same projection with a blocking wait.
Use the result for discovery and load fresh adaptor evidence before a
checked change.

## Read audit and LTM log evidence

Call `openLogReader` with the verified origin of the native file your host
follows. The async and sync Node entry points expose the same synchronous
reader. It decodes chunks from the host transport in process.

```ts
import { openLogReader } from "bigip-control";

// Name the log and the device that it comes from. The reader only reads the text that you give.
const logs = openLogReader({
  source: "audit",
  authority: "site",
  member: "machineId:lab",
  version: "21.1.0.4",
  build: "0.0.3",
});
try {
  // A line of the audit log can name a pool that somebody changed. Use it as a hint, and read the
  // pool again.
  const hints = logs.push(chunk, Date.now());
  for (const hint of hints.evidence) {
    if (hint.pool !== null) schedulePoolRefresh(hints.origin, hint.pool);
  }
} finally {
  logs.close();
}
```

Supply up to 16 KiB per chunk in a `Uint8Array` backed by an ordinary
`ArrayBuffer`. The reader retains partial lines and emits a gap if a line
exceeds the limit. Use `logs.interrupted(receivedAtMs)` after a transport loss.
Reconcile the affected scope with a fresh observation. A log batch retains
its origin, receipt time and evidence after the reader is closed.

### Read RRD history

Call RestDriver.rrdHistory with an RrdQuery for CPU, TMM memory, throughput,
or connections. Give it whole-second Date values for the exclusive start
and inclusive end, and a requested archive resolution in seconds. Use a
trusted REST connection with access to the device's shell utility.

The owned RrdSample includes the verified member and software build, the
UTC read start, and the observed cadence if the returned rows establish
one. Each row has two nullable readings in the reported column order.
Null is an unknown value and zero is a measured value.

The asynchronous driver accepts an AbortSignal. The synchronous Node.js
entry accepts a timeout in milliseconds.
The browser WebAssembly entry supports history through an explicit trusted host.

### Export original RRD files

Use a `RrdArchiveProvider` from `bigip-control/profile` with an observed
`RrdArchiveOrigin` and an explicit byte ceiling. The provider owns the pinned
authenticated connection, verifies read authority, resolves the canonical file
for the exact build, opens a regular file without following a symlink, and
checks the size on the opened object. Supply a consistent immutable snapshot
or a descriptor protected by verified coordination with the writer.

```typescript
import type { RrdArchiveRequest } from "bigip-control/profile";

const request: RrdArchiveRequest = { dataset: "cpu", maxBytes: 8 * 1024 * 1024 };
const archive = await device.rrdArchive(request, expected, provider, { signal });
console.log(archive.receipt.sha256, archive.data.byteLength);
```

The stream gives private `Uint8Array` chunks of at most the requested size.
The SDK requests at most 64 KiB at a time and one sentinel byte at the
ceiling to confirm EOF. It reads the receipt after EOF and closes any stream
that opened, including on failure. The archive owns the original bytes and
its receipt after the native handle is freed. The native SDK verifies
authority, member, build and boot before and after the transfer and checks
consistency, dataset, length, SHA-256 and the format marker before publication.

The async entry accepts synchronous or asynchronous callbacks. Aborting
rejects with `signal.reason`, suppresses late bytes, and closes the stream
once the running provider callback settles. Bound the provider's own I/O.
The sync entry accepts a `SyncRrdArchiveProvider` and a timeout in
milliseconds. This export uses the Node.js native package. Raw archive
import through an explicit trusted WebAssembly host has its own parity gate.

## Inspect configured TLS findings

Use the loaded view for certificate details and cipher settings. The results
own their data and neither projection makes a device request.

```typescript
import { certificateFindings, sslProfileFindings } from "bigip-control";

// Load the certificates. A certificate that the library cannot read is in `unread`, with a reason.
const view = await device.load({ kind: "sys/file/ssl-cert", whole: true, partial: true });
const { certificates, unread } = certificateFindings(view);
// Load two SSL profiles, and the cipher group and the rule that they use.
const profiles = await device.load({ keys: [
  device.key("ltm/profile/client-ssl", "/Common/front"),
  device.key("ltm/profile/client-ssl", "/Common/clientssl"),
  device.key("ltm/cipher/group", "/Common/browser-ciphers"),
  device.key("ltm/cipher/rule", "/Common/browser-ciphers"),
] });
const settings = sslProfileFindings(profiles);
```

Include the actual parent profiles and custom cipher groups and rules in the
profile view. Bundle positions start at one and expiry uses signed Unix
nanoseconds as `bigint`. A `null` group result means unresolved, while an
empty list means the profile has no active post-quantum group. Use the same
functions from `bigip-control/sync` with synchronous loads. Use a fresh
handshake for the served certificate.

## Read configured certificate expiry

Load the certificate-file kind into a view and project the file metadata
without making another device request.

```javascript
import { certificateExpiryInventory } from "bigip-control";

const view = await device.load({ kind: "sys/file/ssl-cert", whole: true, partial: true });
const inventory = certificateExpiryInventory(view);
for (const file of inventory.files) {
  if (file.state === "expires") console.log(file.key.name, file.expiresUnixNs);
}
```

Check the inventory's coverage before interpreting an empty report as absence.
A refused kind is retained when the load uses the partial option. Each file
has either an exact signed Unix nanosecond value or a typed unavailable state.
The sync entry exposes the same projection after a synchronous load.

## Collect a fleet TLS receipt

Use the native Node.js adaptor to collect a verified handshake for one enrolled
rollout path. Derive the trust revision from the PEM roots when reviewing the
rollout. The collector uses the path's reviewed verification name and SNI mode.

```ts
import { observeTLSServing, tlsServingTrustRevision } from "bigip-control/adaptor";

const trustRevision = tlsServingTrustRevision(caPem);
// Use trustRevision in rollout.required when reviewing the rollout.
const proof = await observeTLSServing(rollout, path, {
  endpoint: "192.0.2.10:443",
  caPem,
  timeoutMs: 2000,
}, async connection => {
  const budgetMs = await connection.remainingMs();
  // Correlate this live flow and read the actual selector on the appliance.
  return readServingAttribution(connection.local, connection.peer, budgetMs);
});
```

Return an empty attribution object if the physical owner and selector cannot be
determined. The resulting receipt keeps those fields unknown. Its observation
time uses whole Unix seconds as `bigint`, and the receipt can be passed directly
to `verifyTLSRollout`. The socket is available only within the callback.
Import the same functions from `bigip-control/sync` for a synchronous callback.

## Verify a fleet TLS rollout

Use the approved rollout, the observed configuration inventory and independent
handshake proofs. Each proof identifies the physical serving member and reports
the observed selector, leaf, verified name and trust revision. Pass an absent
server name for a default-profile path with no SNI. Use `bigint` Unix seconds
for observation times and the evaluation time.

```ts
import { verifyTLSRollout } from "bigip-control";

const result = verifyTLSRollout(rollout, inventory, proofs, nowUnixSeconds);
const heldPaths = result.selections.filter(row => row.status !== "verified");
```

A held rollout returns `complete: false`, with fleet-wide reasons in
`scopeHolds` and evidence status for each approved path. A matching configured
leaf can still produce `wrong-served-leaf` when the listener serves an older
certificate. The function is synchronous in both Node.js entry points and
verifies the supplied evidence without contacting the appliance.

## Read an exact TCP connection

Use a native `TmshDriver` and the enrolled physical member, TMOS version
and build. Supply both literal endpoints as `Endpoint` values with ports
and explicit route domains, including zero.

```ts
const query = {
  client: Endpoint.parse("192.0.2.1%0:51000"),
  listener: Endpoint.parse("192.0.2.2%0:443"),
};
const sample = await driver.listenerTCPConnection(enrolled, query, {
  virtualServer: "/Common/checkout",
  virtualAddress: "/Common/192.0.2.2",
}, { credentials, signal });
if (sample.result.match === "unique") {
  const { translatedSource, origin } = sample.result.connection;
  // Either server-side endpoint can be absent.
}
```

`exactTCPConnection` verifies the physical member around the read.
`ownedTCPConnection` also verifies the reviewed floating group.
`listenerTCPConnection` verifies the named virtual and virtual-address
binding around the tuple query. Supply `owner` with the full floating
group path, local CM name and complete peer set. An omitted owner selects
the system local-only group. Ownership reads require protected management
replies. Selector evidence is separate when virtuals share an endpoint.

The sample owns its endpoints and includes exact Unix nanoseconds as a
`bigint`. The async methods accept a signal. Their `bigip-control/sync`
counterparts return the same values directly and accept a timeout in
milliseconds. These live reads require the native host package.

[Installed TCP fixture](test/installed/tcp-evidence.mjs) ·
[Listener binding contract](../../docs/design/agent-sdk-acceptance.md#verify-the-exact-listener-binding)

## Probe an application over HTTP

Use `observeHTTP()` with a literal socket address, the application's HTTP
authority, and a reviewed scope. The authority supplies the TLS verification
name. HTTP/1.x also accepts a separate Host override.

```ts
import { observeHTTP } from "bigip-control/transport";

// Send one request to this address, and make sure that the certificate has this name.
const evidence = await observeHTTP({
  endpoint: "192.0.2.10:443",
  authority: "checkout.example",
  vantage: "support-eu1",
  scopeRevision: "checkout-v2",
  resource: "/health",
  protocol: "HTTP/3",
  timeoutMs: 2000,
});
// Show the status, the address that answered, and the time to the headers in nanoseconds.
console.log(evidence.status, evidence.peer, evidence.headersElapsedNs);
```

TLS uses public Web PKI roots by default. Supply
`trust: { mode: "tls", caPem, leafSHA256 }` for private roots and an optional
exact leaf fingerprint. The result owns the observed peer, protocol, status
and retained headers. A response such as HTTP 302 is returned as evidence.
Transport and verification failures raise typed SDK errors. HTTP/3 failure
does not open a TCP connection.

The default entry runs the probe in a native job without blocking the event
loop. The same API in `bigip-control/sync` blocks until the result is available.

To send an observation over an authenticated host channel, pass it to
`httpProbeReceipt` from `bigip-control/transport` or `bigip-control/sync`.
The receipt represents timestamps as decimal strings and TLS fingerprints as
hexadecimal. The [browser verifier](../wasm/README.md#import-native-http-probe-evidence)
matches it against independently reviewed constraints.

## Probe a serving TLS listener

```ts
import { probeTLSHandshake, type TLSHandshakeObservation } from "bigip-control/transport";

const evidence: TLSHandshakeObservation = await probeTLSHandshake(endpoint, {
  verificationName: "checkout.example",
  sni: "omit",
  caPem,
  timeoutMs: 3000,
});
```

The native probe connects once to a literal IPv4 or bracketed IPv6 socket
address with port. Both `"send"` and `"omit"` verify the DNS name against the
explicit PEM roots. The observation owns the DER and fingerprint byte arrays,
and `startedAtUnixNs` is a `bigint`. Use the sync entry for a direct result
with the same types and SDK errors.

Attribute the physical member independently when the endpoint is shared.
The Wasm package evaluates supplied rollout evidence in the browser.

[Serving evidence contract](../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Inspect a verified TLS connection

```ts
import { Endpoint } from "bigip-control/model";
import { inspectTLSHandshake, type TLSSocketAddress } from "bigip-control/transport";

// The connection table needs the route domain of each address.
function exactEndpoint({ ip, port }: TLSSocketAddress): Endpoint {
  const withDomain = `${ip}%${routeDomain}`;
  return Endpoint.parse(ip.includes(":") ? `[${withDomain}]:${port}` : `${withDomain}:${port}`);
}

// Do a TLS handshake. The library calls the function while the connection is open.
const { handshake, result: sample } = await inspectTLSHandshake(
  endpoint, { verificationName: "checkout.example", sni: "send", caPem, timeoutMs: 5000 },
  async connection => {
    // Find the same connection on the device, in the time that is left.
    const query = { client: exactEndpoint(connection.local), listener: exactEndpoint(connection.peer) };
    const evidence = await driver.exactTCPConnection(expectedMember, query, {
      credentials, signal: AbortSignal.timeout(await connection.remainingMs()),
    });
    if (evidence.result.match !== "unique") {
      throw new Error(`Expected one flow, got ${evidence.result.match}`);
    }
    return evidence;
  },
);
```

The example requires independently established physical member identity and a
direct path whose client-side tuple agrees with the device's view. IPv6
`scopeId` identifies an interface. The device's routing configuration
supplies `routeDomain`.

`TLSConnection` methods return Promises in the main entry. Import the function
and the type from `bigip-control/sync` for direct return values and use
`{ timeout: connection.remainingMs() }` to bound the sync management read.
Evidence objects and the callback result can be retained after the SDK closes
the connection.

[Serving evidence contract](../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Find workload associations

Use `adaptor.estate().workloadAssociations(lookup, resolver)` on a native
Node.js adaptor. Look up a provider-qualified workload with
`{ by: "workload", workload: { provider, name } }` or use
`{ by: "object", object: { authority, key } }` to find workloads related to a
native key. A part key preserves its parent.

The resolver returns its attributed sources with a revision, any partial
coverage reason and the association rows. An ambiguous row carries a reason.
Multiple definite matches can coexist. A partial source with no rows may lack
a known revision. The immutable report retains the original selector and
gives navigation evidence without granting write authority.

Pass `{ signal }` to cancel an async lookup. The resolver can observe the
signal to stop its own I/O. Import `bigip-control/sync` for the synchronous
API and supply an ordinary resolver. This connected lookup is a native Node
operation. Browser association support is tracked separately.
