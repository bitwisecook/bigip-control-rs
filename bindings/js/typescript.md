# BIG-IP TypeScript binding

[Read-only archive drivers](../../reference/typescript/archive/index.html)

[Browse tmsh commands and topics](../../reference/typescript/tmsh/index.html).

[API and driver coverage](../coverage.md)

Use Node.js 18 or later. Build `bigip-control-bridge` as the
[binding index](../README.md) describes. Import `index.mjs` from an ESM
TypeScript file. If you set `module` and `moduleResolution` to `NodeNext`,
TypeScript finds the [API declarations](index.d.mts) next to the module.

```typescript
import { invoke } from "./index.mjs";

const policy = invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }");
if (policy.mode === "at_least") {
  console.log(policy.minimum, policy.monitors);
}
```

The operation name selects the return type. Profiling counters are decimal
strings. For arithmetic, convert them to `bigint`. `BindingError.code` shows why
the library rejected an operation. The optional `{ executable, timeout }`
argument selects the local binary and sets the process timeout in milliseconds.
For the runtime interface, see the [Node.js guide](README.md).

Each layer has a module with its declarations, for example
`bigip-control/adaptor`. The [Node.js guide](README.md#modules-by-layer) gives
the list. `index.mjs` exports the declarations of all layers.

## Open an adaptor

`Adaptor.open` is the front door. The [Node.js guide](README.md#open-an-adaptor)
tells how to build the native module.

```typescript
import { Adaptor, Connection, InDoubtError, Providers, RestDriver, type View } from "./index.mjs";

const https = Connection.https("bigip.example:443", "admin");
const providers = Providers.inMemory().credentials((authority, account) => vault.password(authority, account));
await using adaptor = await Adaptor.open({ "east-a": new RestDriver(https) }, { providers });
const device = adaptor.device("east-a");
const pool = device.key("ltm/pool", "/Common/web");
const view: View = await device.load({ keys: [pool] });
const ratio = view.get(pool)?.parts.get("/Common/web1:80")?.field("ratio");
if (ratio?.state === "known" && ratio.value.type === "integer") {
  const value: bigint = ratio.value.value;
  console.log(value);
}
await using tx = device.transaction({ requestId: "change-1" });
tx.set(pool, ["members", "/Common/web1:80", "ratio"], 5);
try {
  await tx.commit({ signal: AbortSignal.timeout(30_000) });
} catch (error) {
  if (error instanceof InDoubtError) console.error(error.run.id);
  else throw error;
}
```

- `Field` and `Value` are discriminated unions. Test `state`, then `type`.
- Each call that does I/O returns a `Promise`. Only the functions that you give
  can return a value or a `Promise`.
- `bigint` holds each 64-bit integer, such as `Claim.revision`.
- `device.statistics(view, kind)` returns `Promise<Statistics>`. The sync entry returns
  `Statistics` directly. Integer samples are `bigint`, and `StatisticObject` keeps the full
  parent key for a part. `TmctlDriver` can join the ordered list of native drivers.
- `device.adopt` takes `AdoptOptions` and gives `readonly Claim[]`.
  `device.claims` gives `readonly (Claim | null)[]`. `device.transaction` takes
  `TransactionOptions`, with `owner`.
- `error.class` is a string union of the classes of the
  [taxonomy](../../docs/design/errors.md#one-taxonomy).

The sync entry is `bigip-control/sync`, with the declarations in
[sync/index.d.mts](sync/index.d.mts). Its types accept only a sync driver and a
sync resolver, so an `async` function does not compile. `using` closes an
adaptor or a transaction.

`ManagementClient.adaptor` and the properties that read the device for each
access have the `@deprecated` tag. They go in the next minor version.

## Typed classes for each kind

Each module of the catalogue has a subpath with generated declarations, such
as `bigip-control/model/ltm`. The [Node.js guide](README.md#typed-classes-for-each-kind)
tells what the classes do.

```typescript
import { Pool, PoolEdit, type PoolMembers } from "bigip-control/model/ltm";

const view = await device.load({ keys: [Pool.keyOf(device, "/Common/checkout")] });
const checkout: Pool | undefined = Pool.allIn(view).get("/Common/checkout");
const mode: string | null | undefined = checkout?.loadBalancingMode;
const member: PoolMembers | undefined = checkout?.members.get("/Common/web1:80");
const ratio: bigint | null | undefined = member?.ratio;

const edit = new PoolEdit(tx, Pool.keyOf(device, "/Common/checkout"));
edit.members.get("/Common/web1:80").ratio = 5;   // bigint or number
edit.clearDescription();
```

- `Pool.KIND` has the type `"ltm/pool"`, and `Pool.ACCESS` has the type
  `"manage"`, `"read"` or `"refer"`.
- The type check rejects a misspelt field, an assignment to a read class, an
  assignment of `null`, and a value of the wrong type.
- A field of an edit class has a setter. Its getter has the type `never`,
  because an edit holds only changes.

## API reference

- [Planning inputs and profiling types](docs/typescript/operation-types.md)

- [`ObjectId`](docs/typescript/adaptor/object-id.md)
- [`MonitorPolicy`](docs/typescript/adaptor/monitor-policy.md)
- [`PlanStep`](docs/typescript/estate/plan-step.md)
- [`PreviewStep`](docs/typescript/estate/preview-step.md)
- [`WeightedTarget`](docs/typescript/application/weighted-target.md)
- [`ApplicationPlan`](docs/typescript/application/application-plan.md)
- [`ReplayInput`](docs/typescript/profile/replay-input.md)
- [`Replay`](docs/typescript/profile/replay.md)
- [`Options`](docs/typescript/options.md)
- [`BindingError`](docs/typescript/binding-error.md)
- [`invoke`](docs/typescript/invoke.md)

## Typed estate deployment

From the repository root, build the bridge and run the checkout rehearsal with
Node.js and `tsx`. The fixture contains an isolated LTM writer and an isolated
DNS writer.

```sh
make setup
cargo build --locked --bin bigip-control-bridge
export PATH="${CARGO_TARGET_DIR:-target}/debug:$PATH"
npx tsx bindings/js/examples/estate/estate.mts fixtures/estate/checkout-rehearsal.json rollback
```

To deploy the fixture without a publication failure, pass `deploy`.

<!-- example: source bindings/js/examples/estate/estate.mts -->

![The TypeScript estate applies LTM resources before DNS publication and compensates in reverse order.](examples/typescript-estate.svg)

The identities in estate previews, blockers, deployment outcomes and release
allocations have a typed `path`. `identity.path?.folder` gives the folder of
the object. If an authority gives an unqualified name, the identity keeps that
name and its `path` is null.

The package has declarations for these parts of the library:

- the linked object model and the read-only drivers
- HTTP inspection
- estate outcomes and rollout stages
- bytecode with source ranges and jump targets

## Parse a destination

Put `bigip-control-bridge` on PATH. Then run
`npx tsx bindings/js/examples/model/endpoint.mts`. To use your own destination, pass
an endpoint as the first argument. The address, route domain, wildcard spelling
and folder each have their own type.

<!-- example: source bindings/js/examples/model/endpoint.mts -->

## Read a pool monitor policy

Put `bigip-control-bridge` on PATH. Then run
`npx tsx bindings/js/examples/adaptor/monitor_policy.mts`. To use your own policy, pass
a quoted tmsh monitor expression as the first argument. The policy gives each
explicit monitor as a qualified object path.

<!-- example: source bindings/js/examples/adaptor/monitor_policy.mts -->

## Inspect virtual-server routes

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`npx tsx bindings/js/examples/driver/rest.mts /Common/checkout`.

In the query of a typed route, each name can occur only once. The response has
the HTTP status, the repeated headers in `headerEntries`, and the body as a byte
array.

<!-- example: source bindings/js/examples/driver/rest.mts -->

## Read a topology snapshot

Put `bigip-control-bridge` on PATH. Run the script from the repository root.
Use a Node.js version that strips TypeScript types.

```sh
node bindings/js/examples/adaptor/archive.mts scf fixtures/archive-objects.scf
```

Pass a format, a snapshot path and an optional object folder. The sample
objects are in `/Tenant/App`. The archive driver reads SCF, UCS and QKView.

<!-- example: source bindings/js/examples/adaptor/archive.mts -->

## Read managed objects over SSH

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`.
Set `BIGIP_KNOWN_HOSTS` to your OpenSSH known-hosts file. If the SSH service
does not use the default port, set `BIGIP_SSH_PORT`.

If the known-hosts file has no key for the host, the driver records the key and
connects. If the keys are different, the driver refuses the connection. Each SSH
read has a time limit of 30 seconds.

```sh
node bindings/js/examples/driver/tmsh.mts /Common/checkout
```

The example reads an LTM virtual server and follows the links to its pool,
iRules and TCP monitors. The result includes the route domain number, if it is
explicit. It also includes the names of the pool members and their available
endpoints. The probe intervals and timeouts are in seconds.

To select `TmshDriver.overREST()`, set `BIGIP_TMSH_TRANSPORT=rest`. This
transport uses the same credentials with HTTPS on port 443. To use a different
port, set `BIGIP_REST_PORT`.

```sh
BIGIP_TMSH_TRANSPORT=rest node bindings/js/examples/driver/tmsh.mts /Common/checkout
```

<!-- example: source bindings/js/examples/driver/tmsh.mts -->

## Preview a REST request target

Put `bigip-control-bridge` on PATH. The script prints the encoded target of a
nested pool-member route. It does not open a connection. You can pass a
qualified pool path.

```sh
node bindings/js/examples/driver/rest_target.mts
```

<!-- example: source bindings/js/examples/driver/rest_target.mts -->

## Decode a saved timing response

Put `bigip-control-bridge` on PATH. Then run
`node bindings/js/examples/profile/timing.mts /Common/checkout fixtures/profiler/rule-timing.json`.
Use a Node.js version that strips TypeScript types. For Node.js 18, compile the
script first with TypeScript and the Node type declarations.

`RuleTiming` has one row for each event. The optional counters have the type
`bigint | null`.

<!-- example: source bindings/js/examples/profile/timing.mts -->

## Sample timing from a connected rule

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/profile/sample_timing.mts /Common/checkout` on Node.js 26.

A `TimingSample` has the device identity and the event counters. The counters
have the type `bigint | null`. The driver compares the device identity before
and after the read. If the device changes, the method throws a `BindingError`
with the code `bigip.device.identity-changed`.

<!-- example: source bindings/js/examples/profile/sample_timing.mts -->

## Sample a connection table

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/profile/sample_connections.mts 19960` with your listener port.

The sample has the device identity, the two legs of each connection and exact
`bigint` counters. The driver compares the device identity before and after the
read. If the device does not report a counter, its value is `null`.

<!-- example: source bindings/js/examples/profile/sample_connections.mts -->

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/driver/declared.mts /Common/shop`.

`ManagementClient.planDeclared` opens no connection. For the plan that goes back,
exchange the two declarations.
Draft changes with `device.declaredWorkload(document, { owner, requestId })`.
Use a durable journal, load the baseline and review the preview before committing.
Inspect the outcome and its run after the commit.

`compareDeclared` compares a declaration with a saved response. `rehearseDeclared`
runs a plan on a device in memory. The `detail` of a `BindingError` has the `reason`
or the `outcome`.

<!-- example: source bindings/js/examples/driver/declared.mts -->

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
node bindings/js/examples/secret/write_secret.mts "ltm monitor http" /Common/probe password checkout-probe
```

<!-- example: source bindings/js/examples/secret/write_secret.mts -->

A resolver implements `SecretResolver`, or is a `SecretResolverFunction`. Its result
is a `FoundSecret`, or a promise of one. If it does not have the secret, it returns
`null` or `undefined`. The library overwrites an array after its use, so return a
new one for each call. This resolver reads version 2 of the key and value store of
Vault:

```typescript
class VaultSecretResolver implements SecretResolver {
  readonly #address: string;
  readonly #token: string;

  constructor(address: string, token: string) { this.#address = address; this.#token = token; }

  async resolve({ location, version }: SecretLookup): Promise<string | null> {
    const [path, field] = location.split("#");
    const answer = await fetch(`${this.#address}/v1/secret/data/${path}?version=${version ?? 0}`, {
      headers: { "X-Vault-Token": this.#token }, signal: AbortSignal.timeout(10_000),
    });
    if (answer.status === 404) return null;
    if (!answer.ok) throw new Error(`Vault answered ${answer.status}`);
    const { data } = await answer.json() as { data: { data: Record<string, string> } };
    return data.data[field] ?? null;
  }
}

const driver = new RestDriver({ host, username, password, secrets: new VaultSecretResolver(address, token) });
```

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent` takes a `SecretSource` for each kind of source in the map,
and `forApplication` gives the resolver for a driver. The next example makes sure
that an agent can supply the secrets of a plan. It shows the size of each value, or
the reason for a refusal.

Run `node bindings/js/examples/secret/secrets.mts agent.toml manifest.json`.

<!-- example: source bindings/js/examples/secret/secrets.mts -->

A `SecretValue` is `Disposable`, so a `using` declaration clears it at the end of the
block. JavaScript cannot overwrite a string, so this clears only the bytes. A failure
is a `SecretError` with a `SecretReason`. `console.error` also prints its `cause`,
which can have a part of the answer from the store. Thus write only `reason` and
`message` to a log.

[Rules and limits](../protocol/docs/secrets.md)

## Use any tmsh component

The example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.
Put `bigip-control-bridge` on PATH.

```sh
node bindings/js/examples/driver/tmsh_change.mts /Common/web "Web service"
```

<!-- example: source bindings/js/examples/driver/tmsh_change.mts -->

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

## Write an exchange in TypeScript

To send iControl REST requests with your own HTTP client, give a function to
`Exchange`. It gets a `RestRequest` and returns the `Response` of `fetch`, or an
object with `status`, `headers` and `body`. It can be `async`. The library makes the
requests, checks the answers and puts the value of each secret in the request.

The example uses `fetch`. It reads a pool and writes a password to a monitor. Set
`BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD`, `BIGIP_JOURNAL` and `SHOP_CHECKOUT_PROBE`. Run
`node bindings/js/examples/transport/driver.mts /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/js/examples/transport/driver.mts -->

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
`node bindings/js/examples/adaptor/pool_members.mts /Tenant/Apps/backend`.
Use a Node.js version that strips TypeScript types. For an earlier version,
compile the script to JavaScript first.

The getter returns a typed array of `PoolMember` objects. Each `endpoint` is an
`Endpoint`, or `null` if the address is unresolved. If the page data does not
show that the collection is complete, the read throws a `BindingError`.

To use `Pool.readConfiguration()`, pass `--with-monitor`. The typed
`PoolReadback` has the observation revision, the members and the monitor
policy. If the pool changes during the read, it throws a `ProjectionError`.

<!-- example: source bindings/js/examples/adaptor/pool_members.mts -->

## Read TCP monitor timing

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/adaptor/monitor_timing.mts /Common/tcp-check`.
Use a Node.js version that strips TypeScript types. For an earlier version,
compile the script to JavaScript first.

`Monitor.readTiming()` returns a typed result with the observation revision. The
durations are exact integers in seconds. If a duration is larger than the exact
integer range of JavaScript, the method throws a `ProjectionError`.

<!-- example: source bindings/js/examples/adaptor/monitor_timing.mts -->

## Read a virtual server's configuration

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run
`node bindings/js/examples/adaptor/virtual_configuration.mts /Common/frontend`.

`readConfiguration()` returns the typed listener, the optional pool and the
ordered iRules with one revision. To use tmsh over HTTPS, add `--tmsh`. If the
driver cannot establish all the fields, the read throws a `ProjectionError`.

<!-- example: source bindings/js/examples/adaptor/virtual_configuration.mts -->

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../../reference/typescript/rest/index.html).

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`.
From the repository root, run the script with a method, a route template and the
resource keys. Do not escape the keys.

```sh
npx tsx bindings/js/examples/driver/inspect_rest.mts GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

To add query arguments, put `NAME=VALUE` pairs after `--`. The program prints
the HTTP status, the repeated headers and the exact bytes of the response.

<!-- example: source bindings/js/examples/driver/inspect_rest.mts -->
