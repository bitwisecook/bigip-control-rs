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
`driver`, `model`, `adaptor`, `application`, `estate`, `secret` and
`profile`. The examples and the tests are in folders with the same names.
The [layers guide](../../docs/design/layers.md) tells what each layer does.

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
`createClient().adaptor({ authority, driver })`. Managed objects have links to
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
`BindingError` with the code `wrong_device`.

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
exchange the two declarations. A write is possible only on BIG-IP 21.1.0.4, build 0.0.3.
On each other build, `--apply` causes a `BindingError` with the code `deployment_blocked` and sends nothing.

`compareDeclared` compares a declaration with a saved response. `rehearseDeclared`
runs a plan on a device in memory. The `detail` of a `BindingError` has the `reason`
or the `outcome`.

<!-- example: source bindings/js/examples/driver/declared.mjs -->

[Rules and limits](../protocol/docs/declared.md)

## Use secrets

Give the driver a resolver. The adaptor and everything above it have only a
`SecretToken`, and the driver gets the value immediately before it sends the
change. The example writes a password to a monitor, and makes sure that the device
encrypted it.

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME`,
`BIGIP_PASSWORD` and `SECRETS_DIRECTORY`. Put the password in
`SHOP_CHECKOUT_PROBE`, or in the file `checkout-probe` in that directory.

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
- With a `CustomRestDriver`, `tmsh` gives a promise. The methods of a `TmshWriter` always
  give one.

[Rules and limits](../protocol/docs/tmsh.md)

## Write a driver in JavaScript

To send iControl REST requests with your own HTTP client, give a function to
`CustomRestDriver`. It gets a `RestRequest` and returns the `Response` of `fetch`, or an
object with `status`, `headers` and `body`. It can be `async`. The library makes the
requests, checks the answers and puts the value of each secret in the request.

The example uses `fetch`. It reads a pool and writes a password to a monitor. Set
`BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `SHOP_CHECKOUT_PROBE`. Run
`node bindings/js/examples/transport/driver.mjs /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/js/examples/transport/driver.mjs -->

- **Each read gives a promise**, for example `await pool.members`, because your function
  can be `async`. With a driver of the library, a read gives the value.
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
- `applyDeclared` and an `Estate` need a driver of the library.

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
