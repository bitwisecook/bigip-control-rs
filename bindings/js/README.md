# Node.js JavaScript binding

[Read-only archive drivers](../../reference/javascript/archive/index.html)

[Browse tmsh commands and topics](../../reference/javascript/tmsh/index.html).

[API and driver coverage](../coverage.md)

Use Node.js 18 or later. Put `bigip-control-bridge` on PATH and import `index.mjs`.
For TypeScript, see the [TypeScript guide](typescript.md).

```js
import { invoke } from "./index.mjs";

const policy = invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }");
console.log(policy.mode, policy.minimum);
```

To select a binary, or to set a process timeout in milliseconds, pass
`{ executable, timeout }`. By default the process has no timeout, because each
driver has its own. If the library rejects an operation, the call throws
a `BindingError` with the protocol code. Process and JSON failures throw
ordinary JavaScript errors.

See the [operations](../README.md#requests-and-responses). For browsers, see
the [Wasm guide](../wasm/README.md).

## Modules by layer

`index.mjs` exports all of the binding. Each layer also has a module in a
folder with the name of the layer. In the package, import a layer by its
subpath, for example `bigip-control/adaptor`. The subpaths are `transport`,
`driver`, `model`, `adaptor`, `application`, `estate`, `secret`, `profile`
and `sync`. Each module of the catalogue has a subpath of the model, such as
`bigip-control/model/ltm`: see [Typed classes for each kind](#typed-classes-for-each-kind). The examples and the tests are in folders with the same names.
The [layers guide](../../docs/design/layers.md) tells what each layer does.

## Open an adaptor

The front door is `Adaptor.open`. It needs the native module. From the
repository root, build it:

```sh
cargo build --locked -p bigip-control-c
python3 tools/node_binding.py "${CARGO_TARGET_DIR:-target}/debug/libbigip_control_c.a"
```

Then open an adaptor, get a device, load a view and change it in a
transaction:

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
  console.log(outcome.committed, tx.run.id);
} finally {
  await adaptor.close();
}
```

- Each call that does I/O gives a Promise, and takes `{ signal }`. An abort
  stops the wait, and the Promise rejects with `signal.reason`. An abort
  before the admission also ends the request: nothing is sent, and there is
  no run. A run that the device admitted continues. `tx.run` gives it, and
  `run.outcome()` waits for its outcome. `adaptor.run(id)` finds it from
  another process.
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
- `device.adopt(keys, { owner, actor, approval, managed, expected })` records
  a `Claim` of each existing object in the journal. It writes nothing to the
  device. `managed` limits the claim to these fields. `expected`, a view of the
  review, gives a `StaleError` with `bigip.adopt.changed` when an object
  changed. `device.claims(keys)` reads the claims, and
  `device.relinquish(keys, { owner, actor, approval })` ends them. Both read
  only the journal, so they are sync.
- `device.transaction({ owner })` changes objects for that owner. A claim of
  another owner is the blocker `bigip.ownership.other`, and a commit rejects
  with a `ConflictError`. A transaction with no owner changes only unclaimed
  objects.
- A view never changes. A field has a `state`: `known`, `null`, `unset`,
  `unread` or `opaque`. Only a known field has a `value`. A value has a `type`.
  An integer is a `bigint`.
- `await device.statistics(view, "ltm/virtual", { signal })` reads against an existing view of
  that device. It returns samples by object key, along with `unjoined` rows and `refused` fields.
  Integer values and known `timeUnixNs` are `bigint`. Unknown time or epoch is `null`.
  Add `new TmctlDriver(shell)` alongside a REST or tmsh configuration driver to put tmctl in
  the statistics driver order. The sync entry uses the same method with `{ timeout }`.
- `Connection.exchange` takes your HTTP client: an `Exchange`, an object with
  `send(request)` and `verifiesTls`, or a function. `send`, a resolver and a
  credentials function can be sync or `async`. They run on the event loop, and the event loop does not
  stop while the library waits.
- `new ArchiveDriver(Connection.bytes(name, bytes), { format, passphrase })` reads an archive.
  Without a `format` it infers one. The `passphrase` is the `SecretToken` of an encrypted UCS, and
  the resolver of the providers gives its value for each read that needs it.
  `new TmshDriver(Connection.fixture(fixture))` reaches a `FixtureDevice`
  through tmsh, for tests.
- `await using` closes an adaptor or a transaction. A close before a submit
  discards the draft.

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
do not send again.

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
- The classes work with the main entry and with `bigip-control/sync`.
- The first import of a module builds its classes from the compiled catalogue
  of the native module. Each module has a generated `.d.mts` with the types.
  `bigip-control-generate js bindings/js/model` writes the modules and their
  types.

### Names that go away

`createClient().adaptor({ … })` and the properties that read the device for
each access, such as `pool.members`, give a `DeprecationWarning` one time.
Use `Adaptor.open`, `adaptor.device` and `device.load`. They go in the next
minor version. A `RestDriver` or a `TmshDriver` of the library has no profile
in the front door yet, so `createClient().adaptor` with one of them gives no
warning.

## API reference

- [invoke](docs/javascript/invoke.md)
- [BindingError](docs/javascript/binding-error.md)
- [Operations and error codes](../protocol/docs/README.md)

## Native management objects

From the repository root, build the bridge and run the checkout rehearsal.
The fixture contains isolated LTM and DNS authorities. It shows deployment and
compensation.

```sh
make setup
cargo build --locked --bin bigip-control-bridge
export PATH="${CARGO_TARGET_DIR:-target}/debug:$PATH"
node bindings/js/examples/estate/estate.mjs fixtures/estate/checkout-rehearsal.json rollback
```

To deploy the fixture without a publication failure, pass `deploy`.

<!-- example: source bindings/js/examples/estate/estate.mjs -->

![The JavaScript estate checks, applies and compensates the LTM and DNS authorities.](examples/javascript-estate.svg)

The identities in estate previews, blockers, deployment outcomes and release
allocations have a typed `path`. `identity.path?.folder` gives the folder of
the object. If an authority gives an unqualified name, the identity keeps that
name and its `path` is null.

Pass an `ArchiveDriver`, a `RestDriver` or a `TmshDriver` to
`createClient().adaptor({ authority, driver })`. This form is deprecated: see
[Open an adaptor](#open-an-adaptor). Managed objects have links to
other objects, for example `virtual.pool.members`. A driver is not a connection:
each read connects to the device and authenticates again. If a member has no
qualified address, its endpoint is null. The counters of a profile replay are
`bigint`.

## Parse a destination

Put `bigip-control-bridge` on PATH. Then run
`node bindings/js/examples/model/endpoint.mjs`. To use an address from your
configuration, pass a BIG-IP endpoint as the first argument.

<!-- example: source bindings/js/examples/model/endpoint.mjs -->

## Read a pool monitor policy

Put `bigip-control-bridge` on PATH. Then run
`node bindings/js/examples/adaptor/monitor_policy.mjs`. To use your own policy, pass a
quoted tmsh monitor expression.

<!-- example: source bindings/js/examples/adaptor/monitor_policy.mjs -->

## Inspect virtual-server routes

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/driver/rest.mjs /Common/checkout`.

The example reads one page of a collection and one qualified object. Then it
prints the methods that the device advertises for each of the two routes. A
`RestResponse` has the HTTP status, the repeated headers in `headerEntries`,
and the original body as a `Uint8Array`. To decode the body, use `text()` or
`json()`.

<!-- example: source bindings/js/examples/driver/rest.mjs -->

## Read a topology snapshot

Put `bigip-control-bridge` on PATH. The script reads LTM and BIG-IP DNS objects
from an SCF, UCS or QKView. Run it from the repository root.

```sh
node bindings/js/examples/adaptor/archive.mjs scf fixtures/archive-objects.scf
```

Pass a format, a snapshot path and an optional object folder. The sample
objects are in `/Tenant/App`. The last line of the output shows the state of
iRule attachments that the snapshot omits.

<!-- example: source bindings/js/examples/adaptor/archive.mjs -->

<a id="tmsh-ssh"></a>

## Read managed objects over SSH

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`.
Set `BIGIP_KNOWN_HOSTS` to your OpenSSH known-hosts file. If the SSH service
does not use the default port, set `BIGIP_SSH_PORT`.

If the known-hosts file has no key for the host, the driver records the key and
connects. If the keys are different, the driver refuses the connection. Each SSH
read has a time limit of 30 seconds.

```sh
node bindings/js/examples/driver/tmsh.mjs /Common/checkout
```

The example reads an LTM virtual server and follows the links to its pool,
iRules and TCP monitors. The result includes the route domain number, if it is
explicit. It also includes the names of the pool members and their available
endpoints. The probe intervals and timeouts are in seconds.

To select `TmshDriver.overREST()`, set `BIGIP_TMSH_TRANSPORT=rest`. This
transport uses the same credentials with HTTPS on port 443. To use a different
port, set `BIGIP_REST_PORT`.

```sh
BIGIP_TMSH_TRANSPORT=rest node bindings/js/examples/driver/tmsh.mjs /Common/checkout
```

<!-- example: source bindings/js/examples/driver/tmsh.mjs -->

<a id="rest-request-target"></a>

## Preview a REST request target

Put `bigip-control-bridge` on PATH. The script prints the encoded target of a
nested pool-member route. It does not open a connection. You can pass a
qualified pool path.

```sh
node bindings/js/examples/driver/rest_target.mjs
```

<!-- example: source bindings/js/examples/driver/rest_target.mjs -->

## Decode a saved timing response

Put `bigip-control-bridge` on PATH. Then run
`node bindings/js/examples/profile/timing.mjs /Common/checkout fixtures/profiler/rule-timing.json`.

Pass the original JSON text to `parseRuleTiming`, because `JSON.parse` loses
digits of large counters. Event counters are `bigint` values. A counter that is
not in the response is `null`. The script prints the event, the execution count,
the minimum cycles and the abort count.

<!-- example: source bindings/js/examples/profile/timing.mjs -->

## Sample timing from a connected rule

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/profile/sample_timing.mjs /Common/checkout`.

`Rule.sampleTiming()` returns the device identity, the software version, the
event counters and the warning from the device. The driver compares the device
identity before and after the read. If the device changes, the method throws a
`BindingError` with the code `bigip.device.identity-changed`.

<!-- example: source bindings/js/examples/profile/sample_timing.mjs -->

## Sample a connection table

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/profile/sample_connections.mjs 19960` with your listener port.

The sample has the device identity, the two legs of each connection and exact
`bigint` counters. The driver compares the device identity before and after the
read. If the device does not report a counter, its value is `null`.

<!-- example: source bindings/js/examples/profile/sample_connections.mjs -->

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/driver/declared.mjs /Common/shop`.

`ManagementClient.planDeclared` opens no connection. For the plan that goes back,
exchange the two declarations.
Draft changes with `device.declaredWorkload(document, { owner, requestId })`.
Use a durable journal, load the baseline and review the preview before committing.
Inspect the outcome and its run after the commit.

`compareDeclared` compares a declaration with a saved response. `rehearseDeclared`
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

const driver = new RestDriver({ host, username, password, secrets: new VaultSecretResolver(address, token) });
```

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent` takes a resolver for each kind of source in the map, and
`forApplication` gives the resolver for a driver. The next example makes sure that an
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
Put `bigip-control-bridge` on PATH.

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
- With an `Exchange`, `tmsh` gives a promise. The methods of a `TmshWriter` always
  give one.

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
- Operations that do not use a device continue to use the bridge.
- The legacy `Estate` needs a driver of the library.

## Read a pool's configured members

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/adaptor/pool_members.mjs /Tenant/Apps/backend`.

`Pool.members` reads each page of the collection and returns named members with
typed endpoints. An unresolved address is `null`. If the page data does not show
that the collection is complete, the read throws a `BindingError`.

To use `Pool.readConfiguration()`, pass `--with-monitor`. It returns a
`PoolReadback` with the observation revision, the members and the monitor
policy. If the pool changes during the read, it throws a `ProjectionError`.

<!-- example: source bindings/js/examples/adaptor/pool_members.mjs -->

## Read TCP monitor timing

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/adaptor/monitor_timing.mjs /Common/tcp-check`.

`Monitor.readTiming()` returns the interval and timeout in seconds, with their
observation revision. If a duration is larger than the exact integer range of
JavaScript, the method throws a `ProjectionError`.

<!-- example: source bindings/js/examples/adaptor/monitor_timing.mjs -->

## Read a virtual server's configuration

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/adaptor/virtual_configuration.mjs /Common/frontend`.

`readConfiguration()` returns the typed listener, the optional pool and the
ordered iRules with one revision. To use tmsh over HTTPS, add `--tmsh`. If the
driver cannot establish all the fields, the read throws a `ProjectionError`.

<!-- example: source bindings/js/examples/adaptor/virtual_configuration.mjs -->

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../../reference/javascript/rest/index.html).

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`.
From the repository root, run the script with a method, a route template and the
resource keys. Do not escape the keys.

```sh
node bindings/js/examples/driver/inspect_rest.mjs GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

To add query arguments, put `NAME=VALUE` pairs after `--`. The program prints
the HTTP status, the repeated headers and the exact bytes of the response.

<!-- example: source bindings/js/examples/driver/inspect_rest.mjs -->
