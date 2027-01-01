# BIG-IP Go binding

[Getting started](getting-started.md) · [Read a snapshot](read-a-snapshot.md) · [Check a change](check-a-change.md) · [Errors and recovery](errors-and-recovery.md) · [Shared architecture](../../../docs/design/workspace.md)

[Read-only archive drivers](../../../reference/go/archive/index.html)

[Go package reference](../doc.go)

To read or change a device, use the [front door](reference/adaptor/native.md) of the
package `adaptor/native`: `native.Open`, `Adaptor.Device`, `Device.Load` and
`Device.Transaction`. It uses cgo to hold sessions and runs in the linked library. A `Connection` (`native.HTTPS`, `native.SSH`, `native.Fixture`,
`native.Exchange` and others) goes to a driver (`RestDriver`, `TmshDriver` or
`ArchiveDriver`), and `native.Open` takes the `Drivers` of each authority. The
`Credentials` function of the `Providers` gives the password at each login.

The managed snapshot example opens an archive with `native.File` and
`native.ArchiveDriver`. It loads a virtual server and follows its default
pool in one call to `Device.Load`. The resulting view supplies the
destination, the pool and its configured members. The example reports
a member without an address as unresolved and stops if the archive
does not establish the member list.

```sh
cd bindings/go/examples
go run ./adaptor/managed ../../../fixtures/estate/checkout.scf /Common/checkout
```

<!-- example: source bindings/go/examples/adaptor/managed/main.go -->

`Drivers.PreviewEstate` compares a manifest with the devices.
`estate.NewDesiredObject` makes an object for the manifest from a typed pool,
listener, monitor, iRule or DNS configuration. `RestDriver.Inspect` reads an
iControl REST route and returns the HTTP status, an `http.Header` and the bytes
of the body.

The examples below that connect to a device use the small package
[connect](../examples/connect/connect.go). It makes a driver from the environment, and
loads objects.

The package [objects](reference/adaptor/objects.md) has a Go type for each kind, with
typed fields and links. Start with it for a program that reads or changes a device.

[API and driver coverage](../../coverage.md) · [Preview and rehearse an estate](estate-deployment.md)

[Manual index](../../README.md) · [Source](../doc.go)

The local operations also use the linked library through cgo. The downloadable
Go module contains the matching headers and native archive. From a source
checkout, build the C library and
[make it available to cgo](reference/adaptor/native.md#which-calls-need-the-package).
Use a `replace` directive to import the module from a local folder.
Run `go doc` to read the native Go reference.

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
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func main() {
	// Read a monitor rule in the syntax of tmsh. This step does not connect to a device.
	policy, err := model.ParseMonitorPolicy(context.Background(), bigip.Client{}, "/Common/tcp")
	if err != nil {
		log.Fatal(err)
	}

	// Show the parts of the rule as JSON.
	if err := json.NewEncoder(os.Stdout).Encode(policy); err != nil {
		log.Fatal(err)
	}
}
```

Use `Client.Invoke` for an operation that has no typed function. Give it a
pointer for the result. The [protocol manual](../../protocol/docs/README.md)
shows the input of each operation. If the library refuses a request, the method
returns `*APIError`.

## Reference manuals

- [iControl REST routes and methods](../../../reference/go/rest/index.html)
- [tmsh commands and topics](../../../reference/go/tmsh/index.html)
- [Managed BIG-IP objects](../../../reference/go/objects/index.html)
- [Front door: adaptor, device, view and transaction](reference/adaptor/native.md)
- [Objects: types for each kind](reference/adaptor/objects.md)
- [Adaptor and drivers](reference/adaptor/index.md)
- [Estate previews and transactions](reference/estate/index.md)
- [Application releases](reference/application/index.md)

## API reference

- [Client](client.md)
- [APIError](api-error.md)
- [Error taxonomy](reference/adaptor/native.md#errors)
- [MonitorPolicy](monitor-policy.md)

[Operations and error codes](../../protocol/docs/README.md)

## Typed operations

| Function | Input and output |
| --- | --- |
| `model.ParseMonitorPolicy` | tmsh expression to `MonitorPolicy`. |
| `estate.PreviewEstate` | `EstateInput` to an ordered slice of `PreviewStep`. |
| `application.PlanApplication` | `Release` to `ApplicationPlan` and typed allocations. |
| `profile.ReplayProfile` | `ReplayInput` to replay frames and counters. |
| `profile.DisassembleProfile` | `BytecodeRecord` to instructions, source ranges and control flow. |
| `profile.ParseRuleTiming` | Saved stats reply of an iRule to `RuleTiming` with optional `uint64` counters. |

Each function takes the client after the context. Use `go doc -all` with the
path of a package to read the fields and constants. The [estate
types](../estate/manifest.go), the [application types](../application/application.go)
and the [profiling types](../profile/profile.go) are in the packages of their
layers. A counter or source range that can be absent is a pointer.

## Decode a saved timing response

With the native Go SDK installed, run this from `bindings/go/examples`
`go run ./profile/timing /Common/checkout ../rule-timing.json`. The program prints the
event, the number of runs, the minimum cycles and the aborts. A dash shows a
counter that is not in the reply.

<!-- example: source bindings/go/examples/profile/timing/main.go -->

## Sample timing from a connected rule

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run `go run ./profile/sample-timing /Common/checkout`.
`RestDriver.SampleRuleTiming` returns the identity of the device, its warning and the counters of each event.

<!-- example: source bindings/go/examples/profile/sample-timing/main.go -->

## Read a pool monitor policy

With the native Go SDK installed, run this from `bindings/go/examples`
`go run ./model/monitor`. To read your own policy, give a quoted tmsh monitor
expression as the first argument.

<!-- example: source bindings/go/examples/model/monitor/main.go -->

## Read a topology snapshot

The program reads LTM and BIG-IP DNS objects from an SCF, UCS or QKView file. To read the sample, run these commands from the
repository root:

```sh
cd bindings/go/examples
go run ./adaptor/archive scf ../archive-objects.scf
```

The arguments are the format, the path of the file and an optional folder. The
folder must contain the objects that the program names. The default is
`/Tenant/App`.

<!-- example: source bindings/go/examples/adaptor/archive/main.go -->

## Read one object of any kind

From `bindings/go/examples`, run
`go run ./adaptor/object -from ../../../fixtures/archive-objects.scf ltm/pool /Tenant/App/backend`. The
arguments are the component and the full path of an object. To read a device, use
`-from rest`, `-from ssh` or `-from shell`, which is tmsh over HTTPS.

<!-- example: source bindings/go/examples/adaptor/object/main.go -->

## Preview a REST request target

With the native Go SDK installed, run this from `bindings/go/examples`
`go run ./driver/rest-target`. The program prints the encoded request target for a pool
member. The full path of the pool is an optional argument.

<!-- example: source bindings/go/examples/driver/rest-target/main.go -->

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run `go run ./profile/sample-connections 19960` with your
listener port. The sample contains the identity of the device and its
connections. Each connection has `netip.Addr` values, optional route domains and
separate counters for the two legs.

<!-- example: source bindings/go/examples/profile/sample-connections/main.go -->

[Go API reference](../../../go-api/adaptor/native/RestDriver.html#SampleConnections)

## Look up connections across both legs

Use `LookupConnections` on a native REST driver to match the client, listener,
translated source, or origin by address or port. Use `netip.Addr` with an
optional BIG-IP route domain. Every row must match each selector and the reply
must fit the specified row budget. Cancel the request with its context.

```go
sample, err := driver.LookupConnections(ctx, providers, profile.ConnectionLookup{
    Endpoints: map[profile.ConnectionEnd]profile.EndpointMatch{
        profile.Client: {IP: netip.MustParseAddr("192.0.2.80"), RouteDomain: new(model.RouteDomain(7))},
        profile.Origin: {Port: new(uint16(8443))},
    },
    MaxRows: 200,
})
```

The sample owns its query, rows, physical member identity and host read time.
Use `errors.Is(err, bigip.ErrIntegrity)` when the response cannot prove the lookup scope.

[Go API reference](../../../go-api/adaptor/native/RestDriver.html#LookupConnections)

## Count scoped persistence records

Call `PersistenceCount` on a native adaptor device with a protected tmsh
driver. Use `ClientPersistence`, `NodePersistence` or `PoolMemberPersistence`
to select a scope. A `model.Address` preserves an explicit route domain zero.

```go
address := model.NewAddress(netip.MustParseAddr("2001:db8::1")).In(0)
count, err := device.PersistenceCount(ctx, native.PoolMemberPersistence("/Tenant/App/web", address, 8443))
```

The result contains the exact count, query, physical member, running build and
UTC read time. An incomplete reply returns an integrity error. Use the context
to cancel the read. [Shared persistence contract](../../protocol/docs/connection-sample.md#count-scoped-persistence-records)

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run `go run ./driver/declared /Common/shop`.

`declared.PlanDeclared` opens no connection. For the plan that goes back, call it
with the two declarations exchanged. Use a checked workload transaction to
change an application.
[Go workload transaction](reference/adaptor/native.md#plan-onboarding-and-workloads)

`declared.CompareDeclared` compares a declaration with a saved response.
`declared.RehearseDeclared` runs a plan on a device in memory. Use `errors.As` to get a
`DeclarationError` with the `Reason`, or a `DeclaredApplyError` with the `Outcome`.

<!-- example: source bindings/go/examples/driver/declared/main.go -->

[Go API reference](../../../go-api/adaptor/native/RestDriver.html#CheckDeclared) · [Rules and limits](../../protocol/docs/declared.md)

## Deploy an AS3 tenant or an application of FAST

`device.As3Workload` plans one tenant of an AS3 declaration as a transaction. The
declaration is JSON text. AS3 owns the full partition of the tenant, and deletes each
object that is there and not in the declaration. Call `Compare` before the preview:
only a comparison on the device shows what AS3 changes.

```go
// Make a transaction for the tenant. This step does not use the device.
change, err := device.As3Workload(declaration, "Shop", "example-shop", "")
if err != nil {
	return err
}
defer change.Close()

// Compare the tenant with the device.
if err := change.Compare(ctx); err != nil {
	return err
}

// Show each object that AS3 makes, changes or deletes.
reviews, err := change.TenantReviews()
if err != nil {
	return err
}
for _, review := range reviews {
	for _, item := range review.Changes {
		fmt.Println(item.Effect, item.Kind, item.Path)
	}
}
```

For FAST, `device.FastRender` renders a template, and `device.FastWorkload` plans the
application. AS3 deploys it with the other applications of the tenant. The
[example](../examples/adaptor/as3-tenant/main.go) has all the steps. The
[guide](../../../docs/guides/managed-appliance.md) has the rules for secrets, a
lost reply and an undo. A deployment needs a lab record for the exact versions of
AS3 and of BIG-IP.

## Read an AS3, FAST or DO document

The package `document` has a package for each engine: `as3`, `onboarding` (DO), `fast`, `iapps`, `iappslx` and
`declarativeapi`. Each block of a document has its type, and each property is a method. No call here uses a
device.

```go
// Read the declaration, and show what does not follow the types of AS3.
declaration, err := as3.Parse(text)
if err != nil {
	return err
}
for _, finding := range declaration.Findings() {
	fmt.Println(finding)
}

// Find each HTTPS service, in all tenants and applications, and follow its link to a pool.
for path, service := range document.All[as3.ServiceHTTPS](declaration) {
	pool, err := service.Pool().Object()
	if errors.Is(err, objects.ErrNotSet) {
		continue
	} else if err != nil {
		return err
	}
	fmt.Println(path, "uses", pool)
}
```

- A property that is not there gives its default, or `objects.ErrNotSet`. `block.Node().Has("label")` tells if the document gives it.
- A read of a value of a wrong type, and a read of a link to nothing, give an error of the package `bigip`.
- `document.Get[as3.Pool](declaration, "/shop/web/pool")` gives the block at a JSON pointer.

[Example](../examples/document/as3-service/main.go)

## Use secrets

Register a resolver in `native.Providers.Secrets` and stage the field with
`Transaction.Secret`. The preview contains the token. The verified REST driver
gets the value when the transaction sends the change and verifies protected readback.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_JOURNAL`.
Set `SHOP_CHECKOUT_PROBE` to the secret, or set `SECRETS_DIRECTORY` to a
directory containing a file named `checkout-probe`. From `bindings/go/examples`,
run `go run ./secret/write-secret ltm/monitor/http /Common/probe password checkout-probe`
to preview the change. Put `-apply` before the component to accept and commit the step.

<!-- example: source bindings/go/examples/secret/write-secret/main.go -->

A `SecretResolver` has one method, `Resolve`. `SecretResolverFunc` changes a function
into a resolver. Return `ErrSecretNotFound` if the store does not have the secret. This
one reads Vault with the `github.com/hashicorp/vault/api` module:

```go
type VaultSecretResolver struct{ KV *vault.KVv2 }

// Resolve gets one secret. The library calls it just before it writes to the device.
func (resolver VaultSecretResolver) Resolve(ctx context.Context, lookup secret.SecretLookup) ([]byte, error) {
	// The location has the path in Vault and the name of the field, such as shop/probe#password.
	path, field, _ := strings.Cut(lookup.Location, "#")

	// Version 0 is the latest version.
	version, err := strconv.Atoi(cmp.Or(lookup.Version, "0"))
	if err != nil {
		return nil, err
	}

	// Tell the library that the secret does not exist. Another error is a failed read.
	stored, err := resolver.KV.GetVersion(ctx, path, version)
	if errors.Is(err, vault.ErrSecretNotFound) {
		return nil, secret.ErrSecretNotFound
	} else if err != nil {
		return nil, err
	}
	text, found := stored.Data[field].(string)
	if !found {
		return nil, secret.ErrSecretNotFound
	}
	return []byte(text), nil
}

// Give the resolver to the adaptor.
providers.Secrets = VaultSecretResolver{client.KVv2("kv")}
```

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent` has a resolver for each kind of source in the map, and
`ForApplication` returns the resolver for a driver. The next example makes sure that an
agent can supply the secrets of a plan. It shows the size of each value, or the reason
for a refusal.

From `bindings/go/examples`, run `go run ./secret/secrets agent.toml manifest.json`.

<!-- example: source bindings/go/examples/secret/secrets/main.go -->

The resolvers run in your process. The binding clears the slice returned by the
resolver after passing it to the native driver. Use `errors.As` with `*bigip.Error`
to inspect a checked transaction failure.

[Go API reference](../../../go-api/secret/SecretResolver.html) · [Rules and limits](../../protocol/docs/secrets.md)

## Use any tmsh component

The example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.
From `bindings/go/examples`, run `go run ./driver/tmsh-change /Common/web "Web service"`.

<!-- example: source bindings/go/examples/driver/tmsh-change/main.go -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- `TmshArguments` is a list or a group of settings, and a `TmshWord` is one name, option or
  value. `TmshWords` makes arguments that are all words.
- `TmshDriver.Read` runs a `TmshQuery`. `TmshDriver.Writer` gives a `TmshWriter`, and
  its `Run` sends one `TmshCommand`.
- `Transaction` sends commands together or not at all, `Merge` sends configuration text such
  as an iRule, and `Edit` gives the text of one object to your function.
- To find how far a change came, use `errors.As` with a `*TmshError`, and read its
  `Delivery`. The cause can be a `*SecretError`.
- A `SecretToken` can be an argument. Only SSH accepts it.

[Go API reference](../../../go-api/adaptor/native/TmshWriter.html) · [Rules and limits](../../protocol/docs/tmsh.md)

## Write a driver in Go

Use `native.Exchange` to send iControl REST requests with your own HTTP client.
The client adds credentials and validates the certificate. The library makes
the requests, checks the responses and inserts protected values before sending.

The example adds basic authentication to an `http.Transport`. It reads a pool and
commits a protected field update. Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD`,
`BIGIP_JOURNAL` and `SHOP_CHECKOUT_PROBE`. Set `BIGIP_CA_FILE` for a certificate
issued by a private CA. From `bindings/go/examples`, run
`go run ./transport/driver /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/go/examples/transport/driver/main.go -->

- The `adaptor/native` package needs cgo and a C compiler.
  [Build the native library](../../../docs/build-bindings.md#native-modules-for-your-own-driver).
- On Linux, use Go 1.26.12, Go 1.27.5 or a later release. Go 1.26.11 and 1.27.4
  refuse to link the static library of the `adaptor/native` package.
- Keep requests at the configured origin. Send each request once.
- Treat a transport error as an uncertain delivery. Reopen the journal to inspect the run.
- Keep request bodies out of logs. The binding clears the request body after the callback returns.

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run `go run ./adaptor/pool-members /Common/backend` with the
full path of your pool. `LTMPool.Members` gives the members, and
`LTMPoolMember.Endpoint` gives the address and the port of one. If the driver cannot
resolve the address of a member, `Endpoint` returns an error.

Use `--with-monitor` to print the monitor policy and the revision of the same
load.

<!-- example: source bindings/go/examples/adaptor/pool-members/main.go -->

[Go API reference](../../../go-api/objects/LTMPool.html#Members)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run `go run ./adaptor/monitor-timing /Common/tcp-check`. The
result contains the interval and the timeout in seconds, and the revision. The
REST and tmsh drivers read TCP monitors only.

<!-- example: source bindings/go/examples/adaptor/monitor-timing/main.go -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From
`bindings/go/examples`, run `go run ./adaptor/virtual-configuration /Common/frontend`.
The result contains the destination, the optional pool and the iRules in order,
with one revision. If the driver does not establish all the fields, the program
stops with an error. An empty iRule list and an absent pool are valid results.

To read through tmsh with the same HTTPS account, run
`go run ./adaptor/virtual-configuration -tmsh /Common/frontend`.

<!-- example: source bindings/go/examples/adaptor/virtual-configuration/main.go -->

## Follow linked objects and plan changes

Each object has links to the objects that it uses, and `UsedBy` gives the
objects that use it. The [typed objects](reference/adaptor/objects.md) have these links for
each kind. `View.Model` gives the objects of a loaded view for a `Draft`. A
`Draft` contains changes to a view, and `Preview` puts them in a safe order. A
draft does not write to a device.

From `bindings/go/examples`, run `go run ./model/objects` with the path of
`checkout.conf` from `fixtures/objects`. Without a path, the program reads the
device in `BIGIP_HOST` through iControl REST. Change the names in the example to
your own.

A rename changes each object that uses the renamed object. You cannot delete an
object that is in use, and the error lists the objects that use it. A live
device never proves that an object is unused. Thus plan deletions from a UCS
archive or from the full configuration as text.

<!-- example: source bindings/go/examples/model/objects/main.go -->
