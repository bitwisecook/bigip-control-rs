# BIG-IP Go binding

[Read-only archive drivers](../../../reference/go/archive/index.html)

[Go package reference](../doc.go)

Bind an authority to a driver with `client.Adaptor`. The virtual server's
`Pool(ctx)` method follows the default pool, and `Members(ctx)` returns
configured names alongside any resolvable `Endpoint` values. Endpoints
expose `netip.Addr`, an optional route domain and an optional port. A missing
managed projection returns `*ProjectionError`; a confirmed unset default pool
returns `nil` with no error.

```sh
cd bindings/go/examples
go run ./managed ../../../fixtures/estate/checkout.scf /Common/checkout
```

<!-- example: source bindings/go/examples/managed/main.go -->

`Client.Estate` binds a manifest and target for previews, preflight and
deployment. Use `NewDesiredObject` with a typed pool, listener, monitor,
rule or DNS configuration to build desired objects. Route inspection
uses `Adaptor.Route` and returns HTTP status, `http.Header` and body bytes.

[API and driver coverage](../../coverage.md) · [Preview and rehearse an estate](estate-deployment.md)

[Manual index](../../README.md) · [Source](../doc.go)

Package bigip runs BIG-IP reads and offline operations using bigip-control-bridge from PATH or a caller-selected executable. Import this module from a local Go module replacement and run go doc for the API. Save a Go script as main.go in that module and run go run main.go. Calls accept contexts and cancel the child process when the context expires.

```go
package main

import (
	"context"
	"encoding/json"
	"log"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

func main() {
	policy, err := (bigip.Client{}).ParseMonitorPolicy(context.Background(), "/Common/tcp")
	if err != nil {
	    log.Fatal(err)
	}
	result := policy
	if err := json.NewEncoder(os.Stdout).Encode(result); err != nil {
		log.Fatal(err)
	}
}
```

The generic Invoke method accepts the input shapes in the parent README. Pass a result pointer. Protocol rejection returns `*APIError`.

## Reference manuals

- [iControl REST routes and methods](../../../reference/go/rest/index.html)
- [tmsh commands and topics](../../../reference/go/tmsh/index.html)
- [Managed BIG-IP objects](../../../reference/go/objects/index.html)
- [Adaptor and drivers](reference/adaptor/index.md)
- [Estate previews and transactions](reference/estate/index.md)
- [Application releases](reference/application/index.md)

## API reference

- [Client](client.md)
- [APIError](api-error.md)
- [MonitorPolicy](monitor-policy.md)

[Operations and error codes](../../protocol/docs/README.md)

## Typed operations

| Client method | Input and output |
| --- | --- |
| `ParseMonitorPolicy` | Native expression to `MonitorPolicy`. |
| `PreviewEstate` | `EstateInput` to an ordered slice of `PreviewStep`. |
| `PlanApplication` | `Release` to `ApplicationPlan` and typed allocations. |
| `ReplayProfile` | `ReplayInput` to replay frames and counters. |
| `DisassembleProfile` | `BytecodeRecord` to instructions, source ranges and control flow. |
| `ParseRuleTiming` | Saved rule stats body to `RuleTiming` with optional `uint64` counters. |

Use `go doc -all` for type fields and enum constants, or read the
[planning types](../planning.go) and [profiling types](../profiling.go).

## Decode a saved timing response

Put `bigip-control-bridge` on PATH. From `bindings/go/examples`, run
`go run ./timing /Common/checkout ../rule-timing.json`. The output gives
the event, execution count, minimum cycles and abort count. A dash means
the counter was absent.

<!-- example: source bindings/go/examples/timing/main.go -->

## Sample timing from a connected rule

Put `bigip-control-bridge` on PATH and set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. From `bindings/go/examples`, run
`go run ./sample-timing /Common/checkout`. `Rule.SampleTiming` returns the
verified device, appliance warning and event counters.

<!-- example: source bindings/go/examples/sample-timing/main.go -->
Counters are `uint64`; nullable counters and source ranges use pointers.

## Read a pool monitor policy

With `bigip-control-bridge` on PATH, run `go run ./monitor` from
`bindings/go/examples`. Supply a quoted tmsh monitor expression as the
first argument to inspect your own policy.

<!-- example: source bindings/go/examples/monitor/main.go -->

## Read a topology snapshot

Install `bigip-control-bridge` on PATH. The complete program reads LTM and
BIG-IP DNS objects from SCF, UCS or QKView using the typed Go adaptor. To run
against the sample, start at the checkout root and use

```sh
cd bindings/go/examples
go run ./archive scf ../archive-objects.scf
```

Pass a format, a snapshot path, and optionally an object folder. The
example expects the objects named in the program under `/Tenant/App`.

<!-- example: source bindings/go/examples/archive/main.go -->

## Preview a REST request target

Put `bigip-control-bridge` on PATH. From `bindings/go/examples`, run
`go run ./rest-target` to print the encoded target for a pool member.
Pass an optional qualified pool name as the first argument.

<!-- example: source bindings/go/examples/rest-target/main.go -->

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the Go examples
module, run `go run ./sample-connections 19960` with your listener port.
The sample contains the verified appliance identity, native `netip.Addr`
values, optional route domains, and separate counters for the two legs.

<!-- example: source bindings/go/examples/sample-connections/main.go -->

[Go API reference](../../../go-api/Adaptor.html#SampleConnections)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the Go examples
module, run `go run ./pool-members /Common/backend` with your qualified pool
path. `Pool.Members` follows the complete collection and returns a nil
endpoint when a configured member's address is unavailable.

Pass `--with-monitor` to call `Pool.ReadConfiguration`. Its `PoolReadback`
contains named members, the monitor policy and the observation revision.
A pool change during paging returns a `ProjectionError`.

<!-- example: source bindings/go/examples/pool-members/main.go -->

[Go API reference](../../../go-api/Pool.html#Members)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`go run ./monitor-timing /Common/tcp-check` from the Go examples module.
The result holds the interval and timeout in seconds and the read revision.

<!-- example: source bindings/go/examples/monitor-timing/main.go -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Run from the Go examples module. Run
`go run ./virtual-configuration /Common/frontend`.
The managed read returns the listener, optional pool and ordered iRule links
with a single revision. The REST driver requires all three fields to be
present. An explicit empty iRule list and an unset pool are valid results.

Run `go run ./virtual-configuration -tmsh /Common/frontend` to read through tmsh over HTTPS.

<!-- example: source bindings/go/examples/virtual-configuration/main.go -->

## Follow linked objects and plan changes

Every object links to the others it uses, and `UsedBy` gives what uses it. `Adaptor.Load` reads
them into a view that never changes. A `Draft` holds changes to it, and `Plan` puts them in a safe order.
Nothing here writes to a device.

Run `go run ./objects` with the path of `checkout.conf` from `fixtures/objects`.
Without a path, it reads the device in `BIGIP_HOST` over iControl REST.
Change the names in the example to your own.

A rename reaches every user of the object. An object that is in use cannot be deleted, and the error lists its users. A live device never proves that an object is unused, so plan deletions from a UCS archive or the whole configuration as text.

<!-- example: source bindings/go/examples/objects/main.go -->
