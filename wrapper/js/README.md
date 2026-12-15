# Node.js JavaScript binding

[Read-only archive drivers](../rendered/javascript-reference/archive/index.html)

[Browse tmsh commands and topics](../rendered/javascript-reference/tmsh/index.html).

[API and driver coverage](../rendered/coverage.md)

Use Node.js 18 or later with `bigip-control-bridge` on PATH. Import `index.mjs`.
For TypeScript, see the [TypeScript guide](typescript.md).

```js
import { invoke } from "./index.mjs";

const policy = invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }");
console.log(policy.mode, policy.minimum);
```

Pass `{ executable, timeout }` to select a binary or set the process timeout in
milliseconds. An operation failure throws `BindingError` with its protocol
code. Process and JSON failures throw ordinary JavaScript errors.

See the [operations](../README.md#requests-and-responses) and
[Wasm guide](../wasm/README.md) for browsers.

## API reference

- [invoke](../rendered/javascript/invoke.md)
- [BindingError](../rendered/javascript/binding-error.md)
- [Operations and error codes](../rendered/protocol/README.md)

## Native management objects

From the repository root, build the bridge and run the checkout rehearsal.
The fixture uses isolated LTM and DNS authorities to exercise deployment
and compensation.

```sh
make setup
cargo build --locked --bin bigip-control-bridge
export PATH="${CARGO_TARGET_DIR:-target}/debug:$PATH"
node wrapper/examples/javascript_estate.mjs docs/design/f5/examples/checkout-rehearsal.json rollback
```

Pass `deploy` to apply the fixture without injecting a publication failure.

<!-- example: source wrapper/examples/javascript_estate.mjs -->

![The JavaScript estate checks, applies and compensates the LTM and DNS authorities.](../examples/javascript-estate.svg)

Estate previews, blockers, deployment outcomes and release allocations
return identities with a typed `path`. Use `identity.path?.folder` for the
containing folder. An authority that returns
an unqualified name retains that name and has a null `path`.

Use `createClient().adaptor({ authority, driver })` with an `ArchiveDriver`,
`RestDriver`, or `TmshDriver`. Managed objects expose bound references,
including `virtual.pool.members`. A named member without a qualified
address has a null endpoint. Profile replay exposes counters as `bigint`.

## Parse a destination

Run `node wrapper/examples/javascript_endpoint.mjs` after putting
`bigip-control-bridge` on PATH. Pass a BIG-IP endpoint as the first argument
to use an address from your configuration.

<!-- example: source wrapper/examples/javascript_endpoint.mjs -->

## Read a pool monitor policy

Run `node wrapper/examples/javascript_monitor_policy.mjs` with the bridge
on PATH. Pass a quoted tmsh monitor expression to use your own policy.

<!-- example: source wrapper/examples/javascript_monitor_policy.mjs -->

## Inspect virtual-server routes

Put `bigip-control-bridge` on PATH and set `BIGIP_HOST`, `BIGIP_USERNAME`,
and `BIGIP_PASSWORD`. Run `node wrapper/examples/javascript_rest.mjs /Common/checkout`.
The example reads one collection page and a qualified object, then prints
the advertised methods for both. Each `RestResponse` provides the HTTP status,
repeated headers in `headerEntries`, and the original body as a `Uint8Array`.
Use `text()` or `json()` to decode it.

<!-- example: source wrapper/examples/javascript_rest.mjs -->

## Read a topology snapshot

Put `bigip-control-bridge` on PATH. The complete script below reads LTM and
BIG-IP DNS objects from SCF, UCS or QKView. Run it from the checkout root.

```sh
node wrapper/examples/javascript_archive.mjs scf wrapper/examples/archive-objects.scf
```

Pass a format, a snapshot path, and optionally an object folder. The sample
objects use `/Tenant/App`. The output ends with the availability state of
omitted iRule attachments.

<!-- example: source wrapper/examples/javascript_archive.mjs -->

<a id="tmsh-ssh"></a>

## Read managed objects over SSH

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME`,
`BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS` to the connection settings and
your OpenSSH known-hosts file. Set `BIGIP_SSH_PORT` when the service uses
a custom port.

```sh
node wrapper/examples/javascript_tmsh.mjs /Common/checkout
```

The example reads an LTM virtual server and follows its configured pool, iRules
and TCP monitors. The result includes the numeric route domain when it is
explicit, pool-member names with available endpoints, and probe intervals
and timeouts in seconds.

Set `BIGIP_TMSH_TRANSPORT=rest` to select `TmshDriver.overREST()`.
That carrier uses the same management credentials with HTTPS on port 443,
or the port in `BIGIP_REST_PORT`.

```sh
BIGIP_TMSH_TRANSPORT=rest node wrapper/examples/javascript_tmsh.mjs /Common/checkout
```

<!-- example: source wrapper/examples/javascript_tmsh.mjs -->

<a id="rest-request-target"></a>

## Preview a REST request target

Put `bigip-control-bridge` on PATH. The complete script prints the encoded
target of a nested pool-member route without opening a connection.
Give it an optional qualified pool path.

```sh
node wrapper/examples/javascript_rest_target.mjs
```

<!-- example: source wrapper/examples/javascript_rest_target.mjs -->

## Decode a saved timing response

Put `bigip-control-bridge` on PATH and run
`node wrapper/examples/javascript_timing.mjs /Common/checkout wrapper/examples/rule-timing.json`.
The original JSON text goes to `parseRuleTiming`. Event counters are
`bigint` values, with `null` for missing counters. The script prints the
event, execution count, minimum cycles and abort count.

<!-- example: source wrapper/examples/javascript_timing.mjs -->

## Sample timing from a connected rule

Put `bigip-control-bridge` on PATH and set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Run `node wrapper/examples/javascript_sample_timing.mjs /Common/checkout`.
`Rule.sampleTiming()` returns the verified member and software version, the
event counters and any warning. If the device changes during the read, the
method throws a `BindingError` with code `wrong_device`.

<!-- example: source wrapper/examples/javascript_sample_timing.mjs -->

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put
`bigip-control-bridge` on PATH, then run `node wrapper/examples/javascript_sample_connections.mjs 19960`
with your listener port. The sample holds the verified appliance identity,
both connection legs and exact `bigint` counters. Optional counters use
`null` when the appliance leaves them out.

<!-- example: source wrapper/examples/javascript_sample_connections.mjs -->

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put
`bigip-control-bridge` on PATH and run
`node wrapper/examples/javascript_pool_members.mjs /Tenant/Apps/backend`.
`Pool.members` follows the collection pages and returns named members with
typed endpoints. Unresolved addresses use `null`. If the response lacks the
pagination data needed to verify completeness, the read raises a binding error.

Pass `--with-monitor` to use `Pool.readConfiguration()`. It returns
a `PoolReadback` with the observation revision, members, and monitor
policy. If the pool changes during paging, it throws `ProjectionError`.

<!-- example: source wrapper/examples/javascript_pool_members.mjs -->

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put
`bigip-control-bridge` on PATH and run
`node wrapper/examples/javascript_monitor_timing.mjs /Common/tcp-check`.
`Monitor.readTiming()` returns the interval and timeout in seconds and their
observation revision. If a duration exceeds JavaScript's exact integer range,
the method raises `ProjectionError`.

<!-- example: source wrapper/examples/javascript_monitor_timing.mjs -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD` with
`bigip-control-bridge` on PATH. Run
`node wrapper/examples/javascript_virtual_configuration.mjs /Common/frontend`.
`readConfiguration()` returns the typed listener, optional pool handle and
ordered iRule handles with a single revision. Append `--tmsh` to use the HTTPS
tmsh carrier. The read raises a projection error
if the driver cannot establish all fields.

<!-- example: source wrapper/examples/javascript_virtual_configuration.mjs -->

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../rendered/javascript-reference/rest/index.html).

With `bigip-control-bridge` on PATH, set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Run from the repository root and supply a method, a route
template and any unescaped resource keys.

```sh
node wrapper/examples/javascript_inspect_rest.mjs GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

Append query arguments as `NAME=VALUE` pairs after `--`. The program
prints the native HTTP status, repeated headers and exact response bytes.

<!-- example: source wrapper/examples/javascript_inspect_rest.mjs -->
