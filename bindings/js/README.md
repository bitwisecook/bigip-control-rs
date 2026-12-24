# Node.js JavaScript binding

[Read-only archive drivers](../../reference/javascript/archive/index.html)

[Browse tmsh commands and topics](../../reference/javascript/tmsh/index.html).

[API and driver coverage](../coverage.md)

Use a supported version of Node.js, and import `index.mjs`: 22 from 22.12, 24, or 26
from 26.15.1. Earlier releases of 26 have
[CVE-2026-143945](https://nodejs.org/en/blog/vulnerability/december-2026-json-parse-vulnerability),
a fault in `JSON.parse` that can run code from a malformed document. The binding
refuses to load its native module on them.
For TypeScript, see the [TypeScript guide](typescript.md).

```js
import { invoke } from "./index.mjs";

const policy = invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }");
console.log(policy.mode, policy.minimum);
```

From the repository root, build the native module. Each example in this manual uses it:

```sh
cargo build --locked -p bigip-control-c
python3 tools/node_binding.py "${CARGO_TARGET_DIR:-target}/debug/libbigip_control_c.a"
```

`invoke` runs one operation that needs no device, in the process of your program.
If the library rejects the operation, the call throws a `BindingError` with the
protocol code.

See the [operations](../README.md#requests-and-responses). For browsers, see
the [Wasm guide](../wasm/README.md).

## Modules by layer

`index.mjs` exports all of the binding. Each layer also has a module in a
folder with the name of the layer. In the package, import a layer by its
subpath, for example `bigip-control/adaptor`. The subpaths are `transport`,
`driver`, `model`, `adaptor`, `baseline`, `workload`, `application`, `estate`,
`secret`, `profile` and `sync`. Each module of the catalogue has a subpath of the model, such as
`bigip-control/model/ltm`: see [Typed classes for each kind](#typed-classes-for-each-kind). The examples and the tests are in folders with the same names.
The [layers guide](../../docs/design/layers.md) tells what each layer does.

## Open an adaptor

The front door is `Adaptor.open`. Open an adaptor, get a device, load a view and
change it in a transaction:

```js
import { Adaptor, Connection, Providers, RestDriver } from "./index.mjs";

const https = Connection.https("bigip.example:443", "admin");
const providers = Providers.inMemory()
  .credentials((authority, account) => vault.password(authority, account))
  .secrets(resolver);
const adaptor = await Adaptor.open({ "east-a": new RestDriver(https) }, { providers });
try {
  const device = adaptor.device("east-a");              // no I/O
  const pool = device.key("ltm/pool", "/Common/web");   // no I/O
  const view = await device.load({ keys: [pool] });
  const ratio = view.get(pool).parts.get("/Common/web1:80").field("ratio");
  if (ratio.state === "known") console.log(ratio.value);  // { type: "integer", value: 2n }

  const tx = device.transaction({ requestId: "change-1" });
  tx.set(pool, ["members", "/Common/web1:80", "ratio"], 5);
  await tx.load();
  console.log(tx.preview().changes);
  const outcome = await tx.commit({ signal: AbortSignal.timeout(30_000) });
  console.log(outcome.state, tx.run.id);
} finally {
  await adaptor.close();
}
```

- `pool.part("ltm/pool/members", "/Common/web1:80")` gives the key of a part, for
  `tx.add` and `tx.delete`. `key.parent` is the key of its object.
- Each call that does I/O gives a Promise, and takes `{ signal }`. An abort
  stops the wait, and the Promise rejects with `signal.reason`. An abort
  before the admission also ends the request: nothing is sent, and there is
  no run. A run that the device admitted continues. `tx.run` gives it, and
  `run.outcome()` waits for its outcome. `adaptor.run(id)` finds it from
  another process. After a crash, see [Continue after a crash](#continue-after-a-crash).
- A call refuses an option that it does not have, with an `InvalidError` and
  the code `bigip.call.option`. Thus a misspelt `requestID` is an error, and
  the library does not make a random ID.
- `adaptor.device`, `device.key`, `device.transaction`, each edit,
  `tx.preview()` and `tx.check()` do no I/O.
- `tx.preview().irreversible` lists each step that has no inverse, such as a
  secret write with no record of the old secret. `tx.commit()` refuses it with
  `bigip.qualify.irreversible` until `tx.acceptIrreversible()`.
  `tx.forbidIrreversible()` refuses it also after an accept, with
  `bigip.call.irreversible`. `outcome.acceptIrreversible()` and
  `outcome.forbidIrreversible()` do the same for `outcome.revert()`.
- A `Connection` is the transport to one authority: `Connection.https`,
  `ssh`, `shellOverRest`, `asmShell`, `file`, `bytes`, `fixture` or
  `exchange`. It holds no password: at each login, a driver asks the
  `credentials` function of the `Providers`. A driver takes a connection:
  `RestDriver`, `TmshDriver` or `ArchiveDriver`. `TmuiDriver` is only the
  `tmui` option of a REST or tmsh driver.
- The certificate of a device must come from a public certificate authority.
  The option `caFile` or `caPem` of `Connection.https` gives your own
  authorities, such as that of your company, as a PEM file or PEM text. Then
  only those are trusted. The first call fails with the code
  `bigip.transport.certificate` if the certificate is not from them, or does
  not have the name or the address that you connect to in its subject
  alternative name. The certificate that a new BIG-IP makes for itself normally
  does not have it, so give the device its own certificate first.
- A list, such as `[new TmshDriver(ssh), new RestDriver(https)]`, reaches
  one device through more than one driver, in this order. A list takes REST
  and tmsh drivers only: else `Adaptor.open` rejects with
  `bigip.adaptor.drivers`. A read uses the next driver only when the one before it did
  not send. A write goes through the first driver that carries the whole
  change. When no driver carries it alone, it runs as ordered groups, each in
  its own native transaction, and `tx.preview().groups` lists them as
  `{ driver, keys }`. `tx.commit()` refuses groups with `bigip.plan.ordered`
  until `tx.acceptOrdered()`. `outcome.acceptOrdered()` does the same for
  `outcome.revert()`.
- When two drivers give a field differently, the view keeps the value of the
  first driver. `observed.sourceOf(name)` gives the driver of a field, and
  `observed.sources` gives each field that another driver gave.
  `observed.differences` gives the value of each other driver, and
  `view.differences()` lists each difference as
  `{ key, field, kept, source, others }`.
- `tx.activation(key, "in-place")` changes a WAF policy or an access profile
  that traffic uses before the switch, with no copy, and
  `tx.preview().inPlace` lists it as `{ target, reason }`. `"copy"` stages a
  copy and switches to it. Another mode throws an `InvalidError`.
- `tx.preview().warnings` lists what the plan cannot check and the program
  should, each as `{ code, target, reason }`. A warning blocks nothing.
- `device.adopt(keys, { owner, actor, approval, managed, expected })` records
  a `Claim` of each existing object in the journal. It writes nothing to the
  device. `managed` limits the claim to these fields. `expected`, a view of the
  review, gives a `StaleError` with `bigip.adopt.changed` when an object
  changed. `device.claims(keys)` reads the claims, and
  `device.relinquish(keys, { owner, actor, approval })` ends them. Both use
  only the journal, which can be on a disk, so each gives a Promise. In the sync
  entry they wait, and take no `timeout`.
- `device.transaction({ owner })` changes objects for that owner. A claim of
  another owner is the blocker `bigip.ownership.other`, and a commit rejects
  with a `ConflictError`. A transaction with no owner changes only unclaimed
  objects.
- A view never changes. A field has a `state`: `known`, `null`, `unset`,
  `unread` or `opaque`. Only a known field has a `value`. A value has a `type`.
  An integer is a `bigint`.
- `console.log(view)` shows each object with its fields that are set.
  `JSON.stringify(view)` gives every field, with each `bigint` as text. A
  secret field shows only `<encrypted>` or `<clear>`, never its value. The
  text of an iRule or of a monitor string is not a secret field, so do not log
  a view that can have a secret there.
- `await device.statistics(view, "ltm/virtual", { signal })` reads against an existing view of
  that device. It returns samples by object key, along with `unjoined` rows and `refused` fields.
  Integer values and known `timeUnixNs` are `bigint`. Unknown time or epoch is `null`.
  Add `new TmctlDriver(shell)` alongside a REST or tmsh configuration driver to put tmctl in
  the statistics driver order. The sync entry uses the same method with `{ timeout }`.
- `Connection.exchange` takes your HTTP client: an `Exchange`, an object with
  `send(request)` and `verifiesTls`, or a function. `send`, a resolver and a
  credentials function can be sync or `async`. They run on the event loop, and the event loop does not
  stop while the library waits. If one of them throws, its error is the `cause` of the error of the call, also
  when other calls run at the same time. It can repeat a secret, so do not log it. The message does not have its text.
- `new ArchiveDriver(Connection.bytes(name, bytes), { format, passphrase })` reads an archive.
  Without a `format` it infers one. The `passphrase` is the `SecretToken` of an encrypted UCS, and
  the resolver of the providers gives its value for each read that needs it.
  `new TmshDriver(Connection.fixture(fixture))` reaches a `FixtureDevice`
  through tmsh, for tests.
- `await using` closes an adaptor or a transaction. A close before a submit
  discards the draft.

### Continue after a crash

A program can stop after it sent a change and before it got the answer. Make
the same transaction again, with the same `requestId` and a durable journal,
and ask for its run before `load`:

```js
const providers = Providers.journal("/var/lib/bigip").credentials(password);
const adaptor = await Adaptor.open({ "east-a": new RestDriver(https) }, { providers });
const device = adaptor.device("east-a");
const tx = device.transaction({ requestId: "change-1" });
tx.set(device.key("ltm/pool", "/Common/web"), ["members", "/Common/web1:80", "ratio"], 5);
const earlier = await tx.findRun();          // null at the first start
const outcome = earlier ? await earlier.outcome() : await tx.commit();
```

- `tx.findRun()` reads only the journal. It compares the device, the owner and
  the edits, and rejects with a `ConflictError` and `bigip.request.reused` if
  the ID was used for another change.
- A found run is also `tx.run`. A commit then gives the outcome of that run,
  and sends no second change.
- `earlier.outcome()` rejects with the error of the run if it did not commit.
  That answer does not change. Correct the cause, then use a new ID.
- An outcome always means that the device has the values. `outcome.state` is
  `"committed"`, or `"satisfied"` if no evidence shows that this run made them.
  `outcome.committed` is then false, which is not a failure, and `revert()`
  rejects with `bigip.revert.not-owned`. After a crash, a declaration of the
  Declarative API ends as `satisfied`, because the device does not record who
  sent it.
- A run can stay in doubt: `earlier.outcome()` then rejects with an
  `InDoubtError` each time. This can occur if the answer to a change of an iApp
  service or an iApps LX block was lost. No call ends such a run yet. Until then, each
  change of that device through the same journal is refused with
  `bigip.lock.held`. The run is never sent again.
  `(await run.status()).cause` gives the same error without a throw.
- `adaptor.runForRequest(id)` is for a tool that has only the ID. It gives the
  run or null, and compares nothing.

### Set up a device

`device.baseline` has the setup of a device. A read gives a report. In a
report, null means that the device gave no evidence, and it is not false:

```js
const { baseline } = device;
const readiness = await baseline.readiness();
if (!readiness.configurationReady) throw new Error(`not ready: ${readiness.mcpPhase}`);
const draft = baseline.setNetwork({ requestId: "dns-1", service: "dns", nameServers: ["192.0.2.53"] });
await draft.load();
console.log(draft.preview().irreversible);     // review these before the next line
draft.acceptIrreversible();
await draft.commit();
```

| Read | Report |
|---|---|
| `readiness()` | The MCP phase, and whether the device can take configuration |
| `license()` | The version and the dates of the licence |
| `firstContact(token)` | Whether a password is `active`, `expired` or `unconfirmed` |
| `network("dns")` and `network("ntp")` | The management lists. It needs tmsh. |
| `software()` | The images and the boot volumes. It needs tmsh. |

| Method | Draft |
|---|---|
| `replacePassword({ current, replacement, requestId })` | A new password in place of an expired one, from two tokens with versions |
| `provision({ module, level, requestId })` | The level of a module |
| `setNetwork({ service, …, requestId })` | `nameServers` and `search` of `dns`, or `servers` of `ntp` |
| `onboard({ reviewed, document, requestId })` | Declarative Onboarding: the reviewed text, and the token of the same document |
| `installPackage`, `upgradePackage` and `uninstallPackage` | An extension package. An install and an upgrade need the `sha256` of the staged RPM. |
| `installSoftware({ image, sha256, volume, requestId })` | A staged image on a volume that is not active |

- These changes need `Providers.journal(directory)`. A change can end the
  session that sent it, and the program then finds the run in the journal with
  [`findRun`](#continue-after-a-crash).
- A list that `setNetwork` does not get stays as it is.

### Deploy a workload

`device.workloads` has the applications of a device. Each method that changes
the device gives a `Draft`: the steps of a transaction, without the edits. It
does no I/O until `load`, and its `requestId` is necessary.

```js
import { defineWorkload } from "./index.mjs";

const shop = defineWorkload({
  version: 1, application: "shop", owner: "payments",
  components: {
    service: { kind: "ltm/pool", role: "edge", name: "/Common/shop", spec: { "load-balancing-mode": "ratio-member" } },
  },
});
const placement = { edge: "east-a" };          // the authority of each role
const draft = device.workloads.native(shop, { placement, requestId: "change-2" });
const earlier = await draft.findRun();
const outcome = earlier ? await earlier.outcome() : await draft.commit();
for (const status of await device.workloads.status(shop, { placement })) {
  console.log(status.key.name, status.state, status.noStatus);
}
```

| Method | Draft |
|---|---|
| `native(document, { placement, requestId })` | The objects of a document: an object, or YAML or JSON text |
| `declared(document, { owner, requestId })` and `retireDeclared(path, …)` | An application of the Declarative API |
| `createIapp`, `reconfigureIapp` and `retireIapp` | An iApp service |
| `createIappLx`, `updateIappLx` and `setIappLx` | An iApps LX block |

- The names in a document are those of the
  [application schema](../../docs/design/application-schema.md), such as
  `for_each`. `defineWorkload` returns its argument, and gives TypeScript the
  roles and the names of the components.
- `status` changes nothing. A `state` is `available`, `offline`, `absent` or
  `unknown`, and `noStatus` tells why a state is unknown.
- The parameters of an iApp and the inputs of an iApps LX block are a
  `SecretToken`. The resolver of the providers gives the value.
- `device.restore(stored)` also gives a `Draft`.

### The sync entry

For a Node.js script, import `bigip-control/sync` (`sync/index.mjs`). It has
the same names. Each call gives its result, and takes `{ timeout }` in
milliseconds. It accepts only a sync exchange, a sync resolver and a sync
credentials function, and runs them on the thread that waits. `Adaptor.open` refuses an `async` function with an
`UnsupportedError` with the code `bigip.call.async-in-sync`. When the limit
passes, the call throws a `WaitTimeoutError` with the name `TimeoutError`.
Its `run` has the run, if the device admitted it. A limit before the
admission ends the request.

### Errors

Each error of the front door has the class of the
[taxonomy](../../docs/design/errors.md#one-taxonomy), such as `StaleError`
or `InDoubtError`. `instanceof BigipError` matches each class. `InvalidError`
is also a `TypeError`. A value out of range is an `InvalidRangeError`, which is
a `RangeError`, and `instanceof InvalidError` matches it too. `PartialError` is
also an `AggregateError`. Each error has the read-only fields `code`, `class`,
`retry`, `retryAfter`, `delivery`, `operation`, `target`, `device`, `source`,
`native` and `attempts`. A `RefusedError` also has `step`. `cause` has the
error of the layer below. `retryable()` and `isRetryable(error)` are the one
retry question. An `InDoubtError` is never retryable: keep `error.run.id`, and
do not send again. `console.log(error)` shows the `code`, and
`JSON.stringify(error)` gives the fields, without a cause that is not an error of
the library.

Test `error.kind` before `error.class`. An error in doubt keeps the class of
its last try, so its class can be `unavailable`. A class that this version does
not know is an `UnknownBigipError`, which is never retryable.

### Typed classes for each kind

Each module of the catalogue, such as `ltm`, `net` or `sys`, has a subpath:
`bigip-control/model/ltm`. A name with more than one word is in camel case,
such as `bigip-control/model/apiProtection`. Each kind has a class that reads
an `ObservedObject` of a view. Each kind that the library can manage also has
an edit class, which changes it through a transaction.

```js
import { Pool, PoolEdit } from "bigip-control/model/ltm";

const view = await device.load({ keys: [Pool.keyOf(device, "/Common/checkout")] });
const checkout = Pool.allIn(view).get("/Common/checkout");
checkout.loadBalancingMode;                    // "round-robin", or null when it is not set
checkout.members.get("/Common/web1:80").ratio; // 2n

const edit = new PoolEdit(tx, checkout.key);
edit.members.get("/Common/web1:80").ratio = 5;
edit.clearDescription();
```

- A field gives `null` when it is not set or is null. A field that the load
  did not read throws `NotLoadedError`, so an absent value never looks empty.
- An integer is a `bigint`, a flag is a `boolean`, and a list of links is a
  frozen array of full paths. Each other field is a string.
- A field takes the name of the catalogue in camel case. A field with the
  name of a member, such as `name`, gets the suffix `Value`.
- Each field is a getter on the prototype, and each object is frozen. There
  are no proxies: an assignment to a misspelt field throws a `TypeError`.
- A field that the device sets has no edit. To clear a field, call its
  `clear` method. An assignment of `null` throws a `TypeError`. An edit holds
  only changes: read a field from the view.
- `console.log` and `JSON.stringify` of an object give each field that has a
  value, by property name.
- The classes work with the main entry and with `bigip-control/sync`.
- The first import of a module builds its classes from the compiled catalogue
  of the native module. Each module has a generated `.d.mts` with the types.
  `bigip-control-generate js bindings/js/model` writes the modules and their
  types.

### Raw operations of a driver

A `RestDriver` and a `TmshDriver` also have operations that use no adaptor. Each one
gives a Promise, takes `{ providers, signal }` and only reads, but for the
`TmshWriter`.

| Operation | Result |
| --- | --- |
| `rest.route(template, ...keys)` | A `Route` with `get`, `head` and `options` |
| `rest.sampleRuleTiming(rule)` | Event counters of one iRule |
| `rest.sampleConnections(port)` | The connection table of one listener port |
| `rest.declaredApplications()`, `rest.declaredApplication(path)` | Applications of the Declarative API |
| `rest.checkDeclared(plan)` | What prevents a plan |
| `tmsh.read(query)` | A `TmshOutput` |
| `tmsh.writer({ limitSeconds, providers })` | A `TmshWriter`, which sends each change one time |

An error is a `BindingError`, and its `record` has the fields of the taxonomy. If your
exchange failed, its error is the `cause`. The sync entry has the same operations with
`{ providers, timeout }`.

## API reference

- [invoke](docs/javascript/invoke.md)
- [BindingError](docs/javascript/binding-error.md)
- [Operations and error codes](../protocol/docs/README.md)

## Rehearse an estate

Run the checkout rehearsal. The fixture contains isolated LTM and DNS authorities. It
shows deployment and compensation.

```sh
node bindings/js/examples/estate/estate.mjs fixtures/estate/checkout-rehearsal.json rollback
```

To deploy the fixture without a publication failure, pass `deploy`. An
`EstateFixture` opens no connection. An `Estate` has a connected driver for each
authority, and only reads: `await estate.preview()` compares the manifest with the
devices.

<!-- example: source bindings/js/examples/estate/estate.mjs -->

![The JavaScript estate checks, applies and compensates the LTM and DNS authorities.](examples/javascript-estate.svg)

The identities in estate previews, blockers, deployment outcomes and release
allocations have a typed `path`. `identity.path?.folder` gives the folder of
the object. If an authority gives an unqualified name, the identity keeps that
name and its `path` is null.

The counters of a profile replay are `bigint`.

## Parse a destination

Run `node bindings/js/examples/model/endpoint.mjs`. To use an address from your
configuration, pass a BIG-IP endpoint as the first argument.

<!-- example: source bindings/js/examples/model/endpoint.mjs -->

## Read a pool monitor policy

Run `node bindings/js/examples/adaptor/monitor_policy.mjs`. To use your own policy,
pass a quoted tmsh monitor expression.

<!-- example: source bindings/js/examples/adaptor/monitor_policy.mjs -->

## Inspect virtual-server routes

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/driver/rest.mjs /Common/checkout`.

The example reads one page of a collection and one qualified object. Then it
prints the methods that the device advertises for each of the two routes. A
`RestResponse` has the HTTP status, the repeated headers in `headerEntries`,
and the original body as a `Uint8Array`. To decode the body, use `text()` or
`json()`.

<!-- example: source bindings/js/examples/driver/rest.mjs -->

## Read a topology snapshot

The script reads LTM and BIG-IP DNS objects from an SCF, UCS or QKView. Run it
from the repository root.

```sh
node bindings/js/examples/adaptor/archive.mjs scf fixtures/archive-objects.scf
```

Pass a format, a snapshot path and an optional object folder. The sample
objects are in `/Tenant/App`. One load reads the virtual server and follows its
links. The [typed classes](README.md#typed-classes-for-each-kind) read the
fields.

<!-- example: source bindings/js/examples/adaptor/archive.mjs -->

<a id="tmsh-ssh"></a>

## Read managed objects over SSH

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.
Set `BIGIP_KNOWN_HOSTS` to your OpenSSH known-hosts file. If the SSH service
does not use the default port, set `BIGIP_SSH_PORT`.

If the known-hosts file has no key for the host, the driver records the key and
connects. If the keys are different, the driver refuses the connection. Each SSH
read has a time limit of 30 seconds.

```sh
node bindings/js/examples/driver/tmsh.mjs /Common/checkout
```

The example loads an LTM virtual server. Then it loads the pool and the iRules
that the virtual server uses, and the TCP monitors of the pool. The probe
intervals and timeouts are in seconds.

To use `Connection.shellOverRest`, set `BIGIP_TMSH_TRANSPORT=rest`. This
connection sends the tmsh commands with HTTPS on port 443. To use a different
port, set `BIGIP_REST_PORT`.

```sh
BIGIP_TMSH_TRANSPORT=rest node bindings/js/examples/driver/tmsh.mjs /Common/checkout
```

<!-- example: source bindings/js/examples/driver/tmsh.mjs -->

<a id="rest-request-target"></a>

## Preview a REST request target

The script prints the encoded target of a nested pool-member route. It does not open a
connection. You can pass a qualified pool path.

```sh
node bindings/js/examples/driver/rest_target.mjs
```

<!-- example: source bindings/js/examples/driver/rest_target.mjs -->

## Decode a saved timing response

Run
`node bindings/js/examples/profile/timing.mjs /Common/checkout fixtures/profiler/rule-timing.json`.

Pass the original JSON text to `RuleTiming.parse`, because `JSON.parse` loses
digits of large counters. Event counters are `bigint` values. A counter that is
not in the response is `null`. The script prints the event, the execution count,
the minimum cycles and the abort count.

<!-- example: source bindings/js/examples/profile/timing.mjs -->

## Sample timing from a connected rule

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/profile/sample_timing.mjs /Common/checkout`.

`RestDriver#sampleRuleTiming` gives the device identity, the software version, the
event counters and the warning from the device. The driver compares the device
identity before and after the read. If the device changes, the Promise rejects with a
`BindingError` with the code `bigip.device.identity-changed`.

<!-- example: source bindings/js/examples/profile/sample_timing.mjs -->

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/profile/sample_connections.mjs 19960` with your listener
port.

The sample has the device identity, the two legs of each connection and exact
`bigint` counters. The driver compares the device identity before and after the
read. If the device does not report a counter, its value is `null`.

<!-- example: source bindings/js/examples/profile/sample_connections.mjs -->

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/driver/declared.mjs /Common/shop`.

`Declaration.plan` opens no connection. For the plan that goes back,
exchange the two declarations.
Draft changes with `device.workloads.declared(document, { owner, requestId })`.
Use a durable journal, load the baseline and review the preview before committing.
Inspect the outcome and its run after the commit.

`declaration.compare` compares a declaration with a saved response. `plan.rehearse`
runs a plan on a device in memory. The `detail` of a `BindingError` has the `reason`
or the `outcome`.

<!-- example: source bindings/js/examples/driver/declared.mjs -->

[Rules and limits](../protocol/docs/declared.md)

## Use secrets

Give the adaptor a durable journal and a secret resolver through `Providers`.
The transaction stores a `SecretToken` and resolves the value just before the
checked write. The example explicitly accepts the irreversible change and
uses a verified HTTPS exchange to write and confirm a monitor password.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD`, `BIGIP_JOURNAL` and
`SECRETS_DIRECTORY`. Put the monitor password in `SHOP_CHECKOUT_PROBE`
or in the file `checkout-probe` in that directory. If the device uses a
private certificate authority, set `NODE_EXTRA_CA_CERTS` before starting Node.

```sh
node bindings/js/examples/secret/write_secret.mjs "ltm monitor http" /Common/probe password checkout-probe
```

<!-- example: source bindings/js/examples/secret/write_secret.mjs -->

A resolver is an object with a `resolve` method, or a function. It returns a string,
a `Uint8Array` or a `SecretValue`, or a promise of one of these. If it does not have
the secret, it returns `null` or `undefined`. The library overwrites an array after
its use, so return a new one for each call. This resolver reads version 2 of the
key and value store of Vault:

```js
class VaultSecretResolver {
  #address;
  #token;

  constructor(address, token) { this.#address = address; this.#token = token; }

  async resolve({ location, version }) {
    const [path, field] = location.split("#");
    const answer = await fetch(`${this.#address}/v1/secret/data/${path}?version=${version ?? 0}`, {
      headers: { "X-Vault-Token": this.#token }, signal: AbortSignal.timeout(10_000),
    });
    if (answer.status === 404) return null;
    if (!answer.ok) throw new Error(`Vault answered ${answer.status}`);
    return (await answer.json()).data.data[field];
  }
}

const providers = Providers.inMemory().secrets(new VaultSecretResolver(address, token));
```

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent` takes a resolver for each kind of source in the map, and
`forApplication` gives the resolver for one application. The next example makes sure that an
agent can supply the secrets of a plan. It shows the size of each value, or the
reason for a refusal.

Run `node bindings/js/examples/secret/secrets.mjs agent.toml manifest.json`.

<!-- example: source bindings/js/examples/secret/secrets.mjs -->

A failure is a `SecretError` with a `reason`. `console.error` also prints its
`cause`, which can have a part of the answer from the store. Thus write only
`reason` and `message` to a log. JavaScript cannot overwrite a string, so `clear`
overwrites only the bytes of a `SecretValue`.

[Rules and limits](../protocol/docs/secrets.md)

## Use any tmsh component

The example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.

```sh
node bindings/js/examples/driver/tmsh_change.mjs /Common/web "Web service"
```

<!-- example: source bindings/js/examples/driver/tmsh_change.mjs -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- An array in the arguments is a list or a group of settings. A `SecretToken` is the place
  for a secret, and only SSH accepts it.
- `transaction` sends commands together or not at all, `merge` sends configuration text such
  as an iRule, and `edit` gives the text of one object to your function.
- A `TmshError` has the `delivery`, which tells how far the change came.
- `TmshDriver#read` and each method of a `TmshWriter` give a Promise.

[Rules and limits](../protocol/docs/tmsh.md)

## Write an exchange in JavaScript

To send iControl REST requests with your own HTTP client, give a function to
`Exchange`. It gets a `RestRequest` and returns the `Response` of `fetch`, or an
object with `status`, `headers` and `body`. It can be `async`. The library makes the
requests, checks the answers and puts the value of each secret in the request.

The example uses `fetch`. It reads a pool and writes a password to a monitor. Set
`BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD`, `BIGIP_JOURNAL` and `SHOP_CHECKOUT_PROBE`. Run
`node bindings/js/examples/transport/driver.mjs /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/js/examples/transport/driver.mjs -->

- `device.load` returns a promise for the loaded configuration view.
- Send each request one time, with a time limit, and do not follow a redirect.
- If the function fails, the library reports that the result is not known. Its error is
  the `cause`, and its text is not in the message.
- Do not log the body of a request, because it can contain a secret. The library
  overwrites the body after the answer.
- The driver needs the native module of the package, which is for one platform. Without
  it, the constructor throws an error. [Build the
  module](../../docs/build-bindings.md#native-modules-for-your-own-driver) for other
  platforms. There is no such driver in a browser.

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/adaptor/pool_members.mjs /Tenant/Apps/backend`.

One load reads the pool with its members. If the device does not show that the
member list is complete, the field `members` is not `known`. The device can omit
the address of a member. Then the name of its node has the address. To print the
monitor policy and the revision of the pool, pass `--with-monitor`.

<!-- example: source bindings/js/examples/adaptor/pool_members.mjs -->

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/adaptor/monitor_timing.mjs /Common/tcp-check`.

The example prints the interval and the timeout in seconds, and the revision of the
monitor. Each one is a `bigint`.

<!-- example: source bindings/js/examples/adaptor/monitor_timing.mjs -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/adaptor/virtual_configuration.mjs /Common/frontend`.

The view has the listener, the optional pool and the ordered iRules with one
revision. To use tmsh over HTTPS, add `--tmsh`.

<!-- example: source bindings/js/examples/adaptor/virtual_configuration.mjs -->

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../../reference/javascript/rest/index.html).

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the repository root, run
the script with a method, a route template and the resource keys. Do not escape the
keys.

```sh
node bindings/js/examples/driver/inspect_rest.mjs GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

To add query arguments, put `NAME=VALUE` pairs after `--`. The program prints
the HTTP status, the repeated headers and the exact bytes of the response.

<!-- example: source bindings/js/examples/driver/inspect_rest.mjs -->
