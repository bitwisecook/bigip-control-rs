# BIG-IP TypeScript binding

[Read-only archive drivers](../../reference/typescript/archive/index.html)

[Browse tmsh commands and topics](../../reference/typescript/tmsh/index.html).

[API and driver coverage](../coverage.md)

Use Node.js 18 or later and build `bigip-control-bridge` as described in the
[binding index](../README.md). Import `index.mjs` from an ESM TypeScript file.
With `module` and `moduleResolution` set to `NodeNext`, TypeScript picks up
the adjacent [API declarations](index.d.mts).

```typescript
import { invoke } from "./index.mjs";

const policy = invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }");
if (policy.mode === "at_least") {
  console.log(policy.minimum, policy.monitors);
}
```

The operation name selects the return type. Profiling counters are decimal
strings, and callers can convert them to `bigint` when doing arithmetic.
`BindingError.code` identifies an operation rejection. The optional
`{ executable, timeout }` argument selects the local binary and sets the
process timeout in milliseconds. See the [Node.js guide](README.md) for the
runtime interface.

## API reference

- [Planning inputs and profiling types](docs/typescript/operation-types.md)

- [`ObjectId`](docs/typescript/object-id.md)
- [`MonitorPolicy`](docs/typescript/monitor-policy.md)
- [`PlanStep`](docs/typescript/plan-step.md)
- [`PreviewStep`](docs/typescript/preview-step.md)
- [`WeightedTarget`](docs/typescript/weighted-target.md)
- [`ApplicationPlan`](docs/typescript/application-plan.md)
- [`ReplayInput`](docs/typescript/replay-input.md)
- [`Replay`](docs/typescript/replay.md)
- [`Options`](docs/typescript/options.md)
- [`BindingError`](docs/typescript/binding-error.md)
- [`invoke`](docs/typescript/invoke.md)

## Typed estate deployment

From the repository root, build the bridge and run the checkout rehearsal
with Node and `tsx`. The fixture uses an isolated LTM writer and DNS
writer.

```sh
make setup
cargo build --locked --bin bigip-control-bridge
export PATH="${CARGO_TARGET_DIR:-target}/debug:$PATH"
npx tsx bindings/js/examples/estate.mts fixtures/estate/checkout-rehearsal.json rollback
```

Pass `deploy` to apply the fixture without injecting a publication failure.

<!-- example: source bindings/js/examples/estate.mts -->

![The TypeScript estate applies LTM resources before DNS publication and compensates in reverse order.](examples/typescript-estate.svg)

Estate previews, blockers, deployment outcomes and release allocations
return identities with a typed `path`. Use `identity.path?.folder` for the
containing folder. An authority that returns
an unqualified name retains that name and has a null `path`.

The package exposes native declarations for the linked object model,
read-only drivers, HTTP inspection, estate outcomes, rollout stages,
and bytecode with source ranges and jump targets.

## Parse a destination

With the bridge on PATH, run `npx tsx bindings/js/examples/endpoint.mts`.
Pass an endpoint as the first argument to inspect your own destination.
The address, route domain, wildcard spelling and folder retain their
individual types.

<!-- example: source bindings/js/examples/endpoint.mts -->

## Read a pool monitor policy

Run `npx tsx bindings/js/examples/monitor_policy.mts` with the bridge
on PATH. Pass a quoted tmsh monitor expression as the first argument.
The policy exposes each explicit monitor as a qualified object path.

<!-- example: source bindings/js/examples/monitor_policy.mts -->

## Inspect virtual-server routes

Put `bigip-control-bridge` on PATH and set `BIGIP_HOST`, `BIGIP_USERNAME`,
and `BIGIP_PASSWORD`. Run `npx tsx bindings/js/examples/rest.mts /Common/checkout`.
The typed routes accept unique query values. The response exposes HTTP status,
repeated headers in `headerEntries`, and a byte array body.

<!-- example: source bindings/js/examples/rest.mts -->

## Read a topology snapshot

Put `bigip-control-bridge` on PATH. Run the typed script below from the
checkout root on a Node.js release with TypeScript stripping.

```sh
node bindings/js/examples/archive.mts scf fixtures/archive-objects.scf
```

Pass a format, a snapshot path, and optionally an object folder. The sample
objects use `/Tenant/App`. The archive driver handles SCF, UCS and QKView.

<!-- example: source bindings/js/examples/archive.mts -->

## Read managed objects over SSH

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME`,
`BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS` to the connection settings and
your OpenSSH known-hosts file. Set `BIGIP_SSH_PORT` when the service uses
a custom port.

```sh
node bindings/js/examples/tmsh.mts /Common/checkout
```

The example reads an LTM virtual server and follows its configured pool, iRules
and TCP monitors. The result includes the numeric route domain when it is
explicit, pool-member names with available endpoints, and probe intervals
and timeouts in seconds.

Set `BIGIP_TMSH_TRANSPORT=rest` to select `TmshDriver.overREST()`.
That carrier uses the same management credentials with HTTPS on port 443,
or the port in `BIGIP_REST_PORT`.

```sh
BIGIP_TMSH_TRANSPORT=rest node bindings/js/examples/tmsh.mts /Common/checkout
```

<!-- example: source bindings/js/examples/tmsh.mts -->

## Preview a REST request target

Put `bigip-control-bridge` on PATH. The complete script prints the encoded
target of a nested pool-member route without opening a connection.
Give it an optional qualified pool path.

```sh
node bindings/js/examples/rest_target.mts
```

<!-- example: source bindings/js/examples/rest_target.mts -->

## Decode a saved timing response

Put `bigip-control-bridge` on PATH and run
`node bindings/js/examples/timing.mts /Common/checkout fixtures/profiler/rule-timing.json`
on a Node version with TypeScript support. On Node 18, compile the script
with TypeScript and the Node type declarations first. `RuleTiming` gives
each event its own row, with `bigint | null` for optional counters.

<!-- example: source bindings/js/examples/timing.mts -->

## Sample timing from a connected rule

Put `bigip-control-bridge` on PATH and set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Run `node bindings/js/examples/sample_timing.mts /Common/checkout`
on Node 26. The example uses `TimingSample` to access the verified device and
the event counters as `bigint | null`. A changed device raises a
`BindingError` with code `wrong_device`.

<!-- example: source bindings/js/examples/sample_timing.mts -->

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put
`bigip-control-bridge` on PATH, then run `node bindings/js/examples/sample_connections.mts 19960`
with your listener port. The sample holds the verified appliance identity,
both connection legs and exact `bigint` counters. Optional counters use
`null` when the appliance leaves them out.

<!-- example: source bindings/js/examples/sample_connections.mts -->

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put
`bigip-control-bridge` on PATH and run
`node bindings/js/examples/pool_members.mts /Tenant/Apps/backend`
on a Node version with TypeScript stripping. Compile the script to JavaScript
for earlier Node versions. The getter returns a typed array of `PoolMember`
objects. Each `endpoint` is an `Endpoint` or `null` if the address is unresolved.
If completeness cannot be verified from the page data, the read raises a binding error.

Pass `--with-monitor` to use `Pool.readConfiguration()`. The typed
`PoolReadback` retains the observation revision, members, and monitor
policy. If the pool changes during paging, it throws `ProjectionError`.

<!-- example: source bindings/js/examples/pool_members.mts -->

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put
`bigip-control-bridge` on PATH and run
`node bindings/js/examples/monitor_timing.mts /Common/tcp-check`
on a Node version with TypeScript stripping. Compile the script for earlier
versions. `Monitor.readTiming()` returns a typed result with exact integer
durations in seconds and the observation revision. Values outside
JavaScript's exact integer range raise `ProjectionError`.

<!-- example: source bindings/js/examples/monitor_timing.mts -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD` with
`bigip-control-bridge` on PATH. Run
`node bindings/js/examples/virtual_configuration.mts /Common/frontend`.
`readConfiguration()` returns the typed listener, optional pool handle and
ordered iRule handles with a single revision. Append `--tmsh` to use the HTTPS
tmsh carrier. The read raises a projection error
if the driver cannot establish all fields.

<!-- example: source bindings/js/examples/virtual_configuration.mts -->

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../../reference/typescript/rest/index.html).

With `bigip-control-bridge` on PATH, set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Run from the repository root and supply a method, a route
template and any unescaped resource keys.

```sh
npx tsx bindings/js/examples/inspect_rest.mts GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

Append query arguments as `NAME=VALUE` pairs after `--`. The program
prints the native HTTP status, repeated headers and exact response bytes.

<!-- example: source bindings/js/examples/inspect_rest.mts -->
