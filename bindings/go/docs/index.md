# BIG-IP Go binding

[Read-only archive drivers](../../../reference/go/archive/index.html)

[Go package reference](../doc.go)

`client.Adaptor` connects an authority to a driver. The `Pool(ctx)` method of a
virtual server follows the default pool. `Members(ctx)` returns the configured
members. Each member has a name, and an `Endpoint` if the driver can resolve the
address. An endpoint contains a `netip.Addr`, an optional route domain and an
optional port.

If the driver does not establish a property, the method returns
`*ProjectionError`. If the driver confirms that there is no default pool,
`Pool(ctx)` returns `nil` and no error.

```sh
cd bindings/go/examples
go run ./managed ../../../fixtures/estate/checkout.scf /Common/checkout
```

<!-- example: source bindings/go/examples/managed/main.go -->

`Client.Estate` connects a manifest to a deployment target, for previews, checks
and deployments. `NewDesiredObject` makes an object for the manifest from a
typed pool, listener, monitor, iRule or DNS configuration. `Adaptor.Route` reads
an iControl REST route and returns the HTTP status, an `http.Header` and the
bytes of the body.

[API and driver coverage](../../coverage.md) · [Preview and rehearse an estate](estate-deployment.md)

[Manual index](../../README.md) · [Source](../doc.go)

Package bigip uses the bigip-control-bridge program. Put the program on PATH, or
set `Client.Executable`. Use a `replace` directive to import this module from a
local folder. Run `go doc` to read the API. Each call accepts a context. If the
context ends, the bridge process stops.

To run this example, save it as `main.go` in your module and run
`go run main.go`.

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

Use `Invoke` for an operation that has no typed method. Give it a pointer for
the result. The [protocol manual](../../protocol/docs/README.md) shows the input
of each operation. If the bridge rejects a request, the method returns
`*APIError`.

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
| `ParseMonitorPolicy` | tmsh expression to `MonitorPolicy`. |
| `PreviewEstate` | `EstateInput` to an ordered slice of `PreviewStep`. |
| `PlanApplication` | `Release` to `ApplicationPlan` and typed allocations. |
| `ReplayProfile` | `ReplayInput` to replay frames and counters. |
| `DisassembleProfile` | `BytecodeRecord` to instructions, source ranges and control flow. |
| `ParseRuleTiming` | Saved stats reply of an iRule to `RuleTiming` with optional `uint64` counters. |

Use `go doc -all` to read the fields and constants. The [planning
types](../planning.go) and the [profiling types](../profiling.go) are in their
own files. A counter or source range that can be absent is a pointer.

## Decode a saved timing response

Put `bigip-control-bridge` on PATH. From `bindings/go/examples`, run
`go run ./timing /Common/checkout ../rule-timing.json`. The program prints the
event, the number of runs, the minimum cycles and the aborts. A dash shows a
counter that is not in the reply.

<!-- example: source bindings/go/examples/timing/main.go -->

## Sample timing from a connected rule

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. From `bindings/go/examples`, run
`go run ./sample-timing /Common/checkout`. `Rule.SampleTiming` returns the
identity of the device, its warning and the counters of each event.

<!-- example: source bindings/go/examples/sample-timing/main.go -->

## Read a pool monitor policy

Put `bigip-control-bridge` on PATH. From `bindings/go/examples`, run
`go run ./monitor`. To read your own policy, give a quoted tmsh monitor
expression as the first argument.

<!-- example: source bindings/go/examples/monitor/main.go -->

## Read a topology snapshot

Put `bigip-control-bridge` on PATH. The program reads LTM and BIG-IP DNS objects
from an SCF, UCS or QKView file. To read the sample, run these commands from the
repository root:

```sh
cd bindings/go/examples
go run ./archive scf ../archive-objects.scf
```

The arguments are the format, the path of the file and an optional folder. The
folder must contain the objects that the program names. The default is
`/Tenant/App`.

<!-- example: source bindings/go/examples/archive/main.go -->

## Preview a REST request target

Put `bigip-control-bridge` on PATH. From `bindings/go/examples`, run
`go run ./rest-target`. The program prints the encoded request target for a pool
member. The full path of the pool is an optional argument.

<!-- example: source bindings/go/examples/rest-target/main.go -->

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run `go run ./sample-connections 19960` with your
listener port. The sample contains the identity of the device and its
connections. Each connection has `netip.Addr` values, optional route domains and
separate counters for the two legs.

<!-- example: source bindings/go/examples/sample-connections/main.go -->

[Go API reference](../../../go-api/Adaptor.html#SampleConnections)

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run `go run ./declared /Common/shop`.

`Client.PlanDeclared` opens no connection. For the plan that goes back, call it
with the two declarations exchanged. A write is possible only on BIG-IP 21.1.0.4, build 0.0.3.
On each other build, `--apply` returns an `APIError` with the code
`deployment_blocked` and sends nothing.

`Client.CompareDeclared` compares a declaration with a saved response.
`Client.RehearseDeclared` runs a plan on a device in memory. Use `errors.As` to get a
`DeclarationError` with the `Reason`, or a `DeclaredApplyError` with the `Outcome`.

<!-- example: source bindings/go/examples/declared/main.go -->

[Go API reference](../../../go-api/Adaptor.html#CheckDeclared) · [Rules and limits](../../protocol/docs/declared.md)

## Use secrets

Give the driver a resolver in its `Secrets` field. The adaptor and everything above it
have only a `SecretToken`, and the driver gets the value immediately before it sends
the change. The example writes a password to a monitor, and makes sure that the device
encrypted it.

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Set `SHOP_CHECKOUT_PROBE` to the secret, or `SECRETS_DIRECTORY` to
the directory of a file with the name `checkout-probe`. From `bindings/go/examples`,
run `go run ./write-secret "ltm monitor http" /Common/probe password checkout-probe`.

<!-- example: source bindings/go/examples/write-secret/main.go -->

A `SecretResolver` has one method, `Resolve`. `SecretResolverFunc` changes a function
into a resolver. Return `ErrSecretNotFound` if the store does not have the secret. This
one reads Vault with the `github.com/hashicorp/vault/api` module:

```go
type VaultSecretResolver struct{ KV *vault.KVv2 }

func (resolver VaultSecretResolver) Resolve(ctx context.Context, lookup bigip.SecretLookup) ([]byte, error) {
	path, field, _ := strings.Cut(lookup.Location, "#")
	version, err := strconv.Atoi(cmp.Or(lookup.Version, "0")) // 0 is the latest version
	if err != nil {
		return nil, err
	}
	secret, err := resolver.KV.GetVersion(ctx, path, version)
	if errors.Is(err, vault.ErrSecretNotFound) {
		return nil, bigip.ErrSecretNotFound
	} else if err != nil {
		return nil, err
	}
	text, found := secret.Data[field].(string)
	if !found {
		return nil, bigip.ErrSecretNotFound
	}
	return []byte(text), nil
}

driver.Secrets = VaultSecretResolver{client.KVv2("kv")}
```

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent` has a resolver for each kind of source in the map, and
`ForApplication` returns the resolver for a driver. The next example makes sure that an
agent can supply the secrets of a plan. It shows the size of each value, or the reason
for a refusal.

From `bindings/go/examples`, run `go run ./secrets agent.toml manifest.json`.

<!-- example: source bindings/go/examples/secrets/main.go -->

The resolvers run in your process. `WriteSecret` sends the value to the bridge on its
standard input, and then overwrites the slice of the resolver. `SecretAgent.Get`
returns a `SecretValue`. Call its `Clear` method after the write. To find the reason
for a failure, use `errors.As` with a `*SecretError`.

[Go API reference](../../../go-api/SecretResolver.html) · [Rules and limits](../../protocol/docs/secrets.md)

## Use any tmsh component

The example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.
From `bindings/go/examples`, run `go run ./tmsh-change /Common/web "Web service"`.

<!-- example: source bindings/go/examples/tmsh-change/main.go -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- `TmshArguments` is a list or a group of settings, and a `TmshWord` is one name, option or
  value. `TmshWords` makes arguments that are all words.
- `Transaction` sends commands together or not at all, `Merge` sends configuration text such
  as an iRule, and `Edit` gives the text of one object to your function.
- To find how far a change came, use `errors.As` with a `*TmshError`, and read its
  `Delivery`. The cause can be a `*SecretError`.
- A `SecretToken` can be an argument. Only SSH accepts it.

[Go API reference](../../../go-api/Adaptor.html#TmshWriter) · [Rules and limits](../../protocol/docs/tmsh.md)

## Write a driver in Go

To send iControl REST requests with your own HTTP client, give an `http.RoundTripper` to
`RESTOver`. It adds the credentials and validates the certificate. The library makes the
requests, checks the responses and puts the value of each secret in the request.

The example adds basic authentication to an `http.Transport`. It reads a pool and writes
a password to a monitor. Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and
`SHOP_CHECKOUT_PROBE`. From `bindings/go/examples`, run
`go run ./driver /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/go/examples/driver/main.go -->

- **Import the package `native`.** It has the library for one platform, and needs cgo and
  a C compiler. Without the import or without cgo, each call returns an error that says
  this. [Build the library](../../../docs/build-wrappers.md#native-modules-for-your-own-driver)
  for other platforms.
- The request has the context of the call. Send it one time, and do not follow a
  redirect.
- If the transport returns an error, the result is not known. Use `errors.Is` or
  `errors.As` to find that error. Its text is not in the message.
- Do not log the body of a request, because it can contain a secret. The library
  overwrites the body when the transport closes it.
- Operations that do not use a device continue to use the bridge.
- `ApplyDeclared` and an estate need a driver without a transport.

To make a program for macOS much smaller, build it with
`-ldflags=-extldflags=-Wl,-dead_strip`.

[Go API reference](../../../go-api/ReadDriver.html#RESTOver)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run `go run ./pool-members /Common/backend` with the
full path of your pool. `Pool.Members` reads all the pages of the collection. If
the driver cannot resolve the address of a member, its endpoint is nil.

Use `--with-monitor` to call `Pool.ReadConfiguration`. Its `PoolReadback`
contains the members, the monitor policy and the revision. If the pool changes
while the driver reads the pages, the method returns a `ProjectionError`.

<!-- example: source bindings/go/examples/pool-members/main.go -->

[Go API reference](../../../go-api/Pool.html#Members)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run `go run ./monitor-timing /Common/tcp-check`. The
result contains the interval and the timeout in seconds, and the revision. The
REST and tmsh drivers read TCP monitors only.

<!-- example: source bindings/go/examples/monitor-timing/main.go -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run `go run ./virtual-configuration /Common/frontend`.
The result contains the listener, the optional pool and the iRules in order,
with one revision. If the driver does not establish all the fields, the method
returns an error. An empty iRule list and an absent pool are valid results.

To read through tmsh with the same HTTPS account, run
`go run ./virtual-configuration -tmsh /Common/frontend`.

<!-- example: source bindings/go/examples/virtual-configuration/main.go -->

## Follow linked objects and plan changes

Each object has links to the objects that it uses, and `UsedBy` gives the
objects that use it. `Adaptor.Load` reads them into a view that does not change.
`Load` must have an archive or the iControl REST driver. A `Draft` contains
changes to a view, and `Plan` puts them in a safe order. The library does not
write to a device.

From `bindings/go/examples`, run `go run ./objects` with the path of
`checkout.conf` from `fixtures/objects`. Without a path, the program reads the
device in `BIGIP_HOST` through iControl REST. Change the names in the example to
your own.

A rename changes each object that uses the renamed object. You cannot delete an
object that is in use, and the error lists the objects that use it. A live
device never proves that an object is unused. Thus plan deletions from a UCS
archive or from the full configuration as text.

<!-- example: source bindings/go/examples/objects/main.go -->
