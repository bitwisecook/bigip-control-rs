# Go front door: adaptor, device, view and transaction

[Go adaptor](index.md) · [Go manual](../../index.md) · [Source](../../../adaptor/native/doc.go)

The package `adaptor/native` opens an adaptor, gives the device of an authority,
loads objects into a view, and changes them through a transaction. A
transaction gives a durable run and its outcome. The package runs the library in
this process through cgo.

## Which calls need the package

Every call of the front door needs `adaptor/native`. The bridge starts one
process for each call, so it cannot hold a session, a transaction or a run.

| Need | Package | cgo |
|---|---|---|
| `Open`, `Device`, `Load`, `Transaction`, `Run`, `Outcome` | `adaptor/native` | Yes |
| `RestDriver.Inspect`, `TmshDriver.Read`, `TmshWriter`, `Drivers.PreviewEstate`, timing and connection samples | `adaptor/native` | Yes |
| Your `transport.Exchange` for a connection | `transport` (the interface), `adaptor/native` (the connection) | Yes |
| Plans of an estate from saved observations, the model drafts, the profile decoders | The bridge | No |
| The error taxonomy: `bigip.Error`, `bigip.Retryable` | `bigip` | No |

The package needs a C compiler and `libbigip-control.a`. It finds the library in
the folder of the package, or in a folder of `CGO_LDFLAGS`, for example
`CGO_LDFLAGS=-L/opt/bigip/lib`. Without cgo the package has only its value types,
so a program that calls `Open` does not compile.

## Open an adaptor

```go
// Make a connection to a device. It opens at the first read.
https, err := native.HTTPS("bigip.example:443", "deploy", native.TLSOptions{})
if err != nil {
	return err
}
defer https.Close()

// Use the content of an archive as a second device.
lab, err := native.Bytes("lab.ucs", content)
if err != nil {
	return err
}
defer lab.Close()

// Give each device a name, and tell which driver reads it. The journal keeps the state of
// each change, for a recovery after a crash.
adaptor, err := native.Open(ctx, native.Drivers{
	"east-a": {native.RestDriver{Connection: https}},
	"lab":    {native.ArchiveDriver{Connection: lab}},
}, native.Providers{Journal: "/var/lib/shop/journal", Secrets: resolver, Credentials: password})
if err != nil {
	return err
}
defer adaptor.Close()

// Select one device by its name. This step does not connect.
device, err := adaptor.Device("east-a")
```

Three things open a device: a connection, a driver over it, and the adaptor.

A `Connection` is the transport to one authority. It holds no password.

| Constructor | Transport |
|---|---|
| `HTTPS(authority, account, TLSOptions)` | HTTPS to a management authority, such as `bigip.example:443`. The zero `TLSOptions` trusts the public certificate authorities. `CAFile` or `CAPEM` gives your own. |
| `SSH(authority, account, knownHosts)` | SSH, with an OpenSSH known-hosts file. A changed host key fails. |
| `ShellOverREST(https)` | The device shell and tmsh through iControl REST of an HTTPS connection |
| `ASMShell(shell)` | The `/mgmt/tm/asm` routes through the device shell, for `TmshDriver.ASM` |
| `File(path)` | A local UCS, SCF or QKView file, read when a driver asks |
| `Bytes(name, content)` | An archive in memory. The connection keeps a copy. |
| `Fixture(device)` | iControl REST and tmsh of a `FixtureDevice` in memory, for tests |
| `Exchange(exchange, verifiesTLS)` | iControl REST through your `transport.Exchange`. Set `verifiesTLS` only if it verifies the certificate of the appliance. The library sends a secret only through such an exchange. |

- Each constructor returns `(*Connection, error)`. An authority that is not
  valid is the code `bigip.connection.authority`. A connection that has no
  shell for `ShellOverREST` or `ASMShell` is `bigip.connection.carrier`.
- `Connection.WithAccount(account)` is a copy for another account. A driver
  reads the roles of the account at the first qualify, and refuses what they
  do not permit.
- A driver keeps a copy of its connection, so you can close yours after `Open`.

A driver takes a connection. It is a Go value. A `*Connection` is also a driver: the
library then selects the driver of the transport.

- `RestDriver{Connection, Tmui}`: iControl REST, for reads and writes.
- `TmshDriver{Connection, Tmui, ASM, Shell}`: tmsh, for reads and writes. `ASM`
  carries the `/mgmt/tm/asm` routes, and `Shell` is for ZoneRunner.
- `ArchiveDriver{Connection}`: a UCS, an SCF or a QKView. It is read-only.
- `TmuiDriver{Connection}`: the tmui driver over HTTPS, for the items that only
  the Configuration utility writes. It is only the `Tmui` option of a REST or a
  tmsh driver.
- `CachedDriver{Driver, MaxAge, MaxBytes}` and `DriverList{...}`: a
  [cache and a list](#use-a-cache-and-a-list-of-drivers) of these drivers.

`Drivers` give each authority one driver or more, in order, such as
`native.Drivers{"east-a": {native.TmshDriver{Connection: fixture}, native.RestDriver{Connection: exchange}}}`.
A read uses the next driver only when the one before it did not send. A write
goes through the first driver that carries the whole change. More than one
driver for an authority must all be REST or tmsh drivers: another list is the
error `bigip.adaptor.drivers`.

`Providers` has three fields:

- `Journal`: the folder of a durable journal. An empty one keeps the journal in
  memory, until the process ends.
- `Secrets`: a `secret.SecretResolver`. The driver calls it just before the
  send. Use `secret.SecretResolverFunc` for a function.
- `Credentials`: a `CredentialsFunc`,
  `func(ctx, authority, account string) ([]byte, error)`. The driver asks it
  for the password of an account at each login, so a rotation needs no new
  connection. The library overwrites the slice after the login. An error or an
  empty password fails the login with the code `bigip.credentials.failed`, of
  the class unauthenticated. A login without a function is
  `bigip.credentials.none`. `Open` gives the function to each connection that
  has none yet, and a connection keeps the first one that it gets.

## Load a view

```go
// Read one pool, and follow its links to the monitors. Only this step reads the device.
pool, err := device.Key("ltm/pool", "/P/checkout")
view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{pool}, Follow: []string{"monitor"}})

// Get a field by its catalogue name. Examine its state before you use the value.
observed, ok := view.Get(pool)
mode, ok := observed.Field("load-balancing-mode")

// The parts of a pool are its members.
for _, part := range observed.Parts() {
	ratio, _ := part.Observation.Field("ratio")
	fmt.Println(part.Name, ratio.Value)
}
```

The [typed objects](objects.md) are the usual way to read a view. Use the names of the
catalogue, as here, only for a program that gets the kind or the field at run time.

| Option of a load | Effect |
| --- | --- |
| `Kinds` | Reads every object of each kind, such as `ltm/pool`. |
| `Keys` | Reads these objects. It sends less than a load of the kind. |
| `Follow` | Also reads the objects at the end of each path of links. |
| `Whole` | Says that the account sees every partition. |
| `Partial` | Keeps the load if the device refuses a kind. `View.Refused` gives the error of each such kind. |
| `MaxAge` | The maximum age of an answer from a cache. Without it, the limit of the cache applies. |

`Estate.Load` reads the same objects from every device of the adaptor, some at the same time. A
device that fails has its error in place of its view.

`Device.Identity` reads the version and the build. `Device.Access` reads the shell, the roles and
the partitions of the account.

`Device.Key` checks the catalogue kind, and does no I/O. `Key.Part` gives the key
of a part, such as `pool.Part("ltm/pool/members", "/Common/web1:80")`, for
`Transaction.Add` and `Transaction.Delete`. `Key.Parent` gives the key of its
object. Compare keys with `==`. A view never changes,
and access does no I/O. A field has a state: `Known`, `Null`, `Unset`, `Unread` or
`Opaque`. Examine the state before you use the value. A `Value` is a tagged
value: text, integer, flag, address, endpoint or list.

With more than one driver, the first driver in the order of the `Drivers` gives
`Observation.Source`. When two drivers give a field differently, the first
driver wins.

- `Observation.SourceOf(name)` gives the driver of a field.
- `Observation.Sources()` gives the driver of each field that another driver
  gave, because the first driver does not give it.
- `Observation.Differences()` gives each field that another driver gives with a
  different value: each other driver and its `Field`, as a `SourceField`.
- `View.Differences()` lists each such field as a `SourceDifference`: `Key`,
  `Field`, `Kept` (or nil), `Source` and `Others`.

## Use a cache and a list of drivers

A cache and a list are drivers too, so they nest in any order:

| Tree | Use |
| --- | --- |
| `DriverList{rest, tmsh}` | A read uses the first driver that answers. The next driver gives the fields that the first does not give, and answers if a request to the first was not sent. A write goes through the first driver that can carry it. |
| `CachedDriver{Driver: driver, MaxAge: 5 * time.Minute}` | `Device.Load` and `Device.Names` can give an answer that the cache kept. |
| `DriverList{CachedDriver{Driver: rest, MaxAge: age}, tmsh}` | Only the answers of iControl REST are kept. |
| `CachedDriver{Driver: DriverList{rest, tmsh}, MaxAge: age}` | The joined answers are kept. |

This program puts a cache in front of a list:

<!-- example: source bindings/go/examples/adaptor/cached-drivers/main.go -->

- **A cache is your choice.** Without one, nothing is kept. You give the maximum age, and
  the memory if 64 MiB is not right. The data is in memory only, and secret values are not
  in it.
- **A write never uses a cache.** A transaction, its readback, an adoption and a recovery
  read from the device. Each write, file transfer and ConfigSync push of this adaptor
  empties the caches of all its devices. While a write runs or is in doubt, the caches of
  its device give nothing.
- **A cache does not see a change by another program,** such as the Configuration utility
  or a ConfigSync that starts on a peer. Give
  `LoadOptions.MaxAge` a shorter time, or `new(time.Duration(0))` for an answer of the device.
  `Device.ClearCaches` empties the caches.
- **A view can have answers of different ages.** `View.ReadAt` gives the time of the oldest one.
- **An archive does not go into a cache.** The driver opens the file one time, so open a
  new adaptor for a file that changed.
- **All drivers of a list must reach one device.** The list compares the version, the build
  and the base MAC before it uses a second driver, and before each write. If they are
  different, the code is `bigip.device.identity-changed`. If the account of a driver cannot
  see the base MAC, that driver cannot write in a list. The code is
  `bigip.device.identity-unknown`.
- **Each driver has a name,** such as `rest` or `tmsh`, and the journal keeps the name for
  each change. Give a second driver of the same type a name with the field `Name`. A recovery uses
  the driver with that name. A cache and a list have no name.

## Plan onboarding and workloads

`device.FirstContactPassword(current, replacement, requestID)` drafts an expired management
password replacement from two versioned tokens. Use a durable journal and
accept the irreversible step before submitting. Readback tests the replacement
credential through the same verified connection. Recovery probes the credential
again without resending the change.

`device.FirstContact(ctx, current)` probes the REST driver's configured account
with a bootstrap password token. The result gives `active`, `expired`, or
`unconfirmed`, and the HTTP status. It uses a verified connection. A custom
exchange must send the prepared Authorization header as supplied.

`device.BaselineReadiness(ctx)` reads the MCP phase and the configuration,
licensing and provisioning flags through a configured REST or tmsh driver.
Unknown fields are nil. `ConfigurationReady` requires a running MCP phase
and an affirmative configuration readiness flag.

`device.LicenseStatus(ctx)` reads the licensed version, platform, end date and
service-check date through a protected live REST or tmsh carrier. A nil field
means the device supplied no evidence. The two dates use the device's format.

`device.ConfigSyncGroup(ctx, "/Common/edge")` reads one management
endpoint's view of the group's membership and revisions through a
protected tmsh carrier. A nil revision means the device has yet to report
a known commit for that member.

Use `adaptor.Estate()` to preview a reviewed group push with
`PreviewConfigSync(ctx, intent)`. After reviewing the group footprint and
accepting the receiving save, call `ApplyConfigSync` with that intent and a
stable request ID. Reuse that request after an uncertain result to recover
by readback. `ConfigSyncStatus` reads the persisted record. The operation
requires a durable journal and a qualified shared software build.

`estate.WorkloadStage(options)` compiles a native document into an ordered
stage. Under the `hold` policy, `options.ConfigSync` can attach manual sync
groups to their writers. List the writer in the stage's authority order and
give the complete writer and receiver inventory in `Before`. Configure a
protected tmsh driver for every peer. `AcceptReceivingSave` authorizes the
receiver to persist changes and `TrafficGroup` identifies the floating group
for the active-member readiness check.

`stage.Preview(ctx)` returns the prior peer evidence with the participant plans
and the workload approval for `CommitApproved`. `stage.PreviewConfigSync(ctx)`
reads just the prior group evidence. A
reopened stage with the same options can `Recover` by readback after an
uncertain push. `Status` and `Recover` report the captured revision, peer
evidence and serving member under the ConfigSync participant's label.

A stage can stay `decided` when no recovery can finish it, and it then keeps
its devices reserved. Call `Recover` once more, read each device and decide
which value is right. Then `estate.CloseStage(ctx, stage.ID(), "dana", "keep
the new ratio")` ends the stage as `partial`. It changes no value on a device,
and `Closed` of the status gives the actor, the reason and the time. It fails
with `bigip.lock.held` while a push of the stage has no known result, or a run
of a decided stage. A stage without a decision can end while a device does not
answer: `FirstFailure` then names that device, and each device that keeps a
change, with the objects.
`Estate.Close` only frees the handle.

`device.NetworkSettings(ctx, service)` reads the management DNS or NTP lists
through tmsh. `device.NetworkBaseline(settingsJSON, requestID)` drafts list
replacements. The JSON names the service and the ordered lists to manage.
Omitted lists stay unmanaged and an empty list clears the field.

`device.SoftwareInventory(ctx)` reads staged ISO images and boot volume status
through tmsh. `device.SoftwareInstall(image, sha256, volume, requestID)` drafts
installation on an inactive volume. Applying it requires a qualified route
and a durable journal. Booting the target volume is a separate operation.

`device.Provisioning(module, level, requestID)` drafts one device provisioning
change. `device.Onboarding(reviewedJSON, documentToken, requestID)` drafts
Declarative Onboarding from the reviewed scope. The versioned token supplies
the document at submission.

`device.ExtensionPackage(action, packageName, requestID)` drafts a device
extension install or uninstall of one exact RPM identity without `.rpm`.

`device.ExtensionUpgrade(previous, replacement, requestID)` drafts an
explicit replacement from the reviewed installed identity to a staged RPM of
the same name and architecture.

Use `device.ExtensionWithDigest(packageName, previous, sha256, requestID)`
to submit an install or upgrade. Give an empty `previous` for install. The
device reads the staged RPM digest before the package task is sent.

`device.Workload(document, placement, requestID)` compiles a native YAML or
JSON workload. Placement maps roles to authorities. The document supplies the
owner and declares which resources the workload only reads.

`device.WorkloadStatus(ctx, document, placement)` reads the state of each object
and entry that the workload writes: `available`, `offline`, `absent` or
`unknown`. `NoStatus` tells why a state is unknown. The other fields have the
words of the device. The read changes no run.

`device.DeclaredWorkload(document, owner, requestID)` drafts a Declarative
API workload from JSON. The baseline determines whether the draft creates or
replaces the application. Use a stable request ID and a durable journal for
recovery. Load the baseline and review the preview before committing. Inspect
`outcome.Committed()` and `outcome.Run()` after the call. Protected inputs
require a separate resolver path.

`device.DeclaredRetirement(path, owner, requestID)` drafts retirement of one
Declarative API application. Give the full path, such as `/Common/shop`,
and the explicit owner. Load the baseline, review the preview, and call
`tx.AcceptIrreversible()` before committing the deletion.

`device.IAppCreation(name, template, generation, parameters, owner, requestID)`
drafts creation of a classic iApp. The parameter reference is versioned. The
driver resolves its JSON only at submission, after checking the reviewed
template generation.

`device.IAppReconfiguration(name, template, generation, parameters, owner, requestID)`
reruns the reviewed template of an existing service with versioned inputs.
Readback identifies the acknowledged service generation and gives partial audit evidence.

`device.IAppRetirement(name, owner, requestID)` drafts irreversible
retirement of the named service. The preview includes the service's folder.

`device.IAppsLXCreation(name, templateID, generation, inputs, owner, requestID)`
drafts a new unbound block. The versioned reference supplies a JSON mapping
of input IDs to values. The run outcome audit identifies the block UUID from
the acknowledgement after the readback confirms the new instance.

`device.IAppsLXInputUpdate(blockID, inputs, owner, requestID)` drafts a
replacement of the input mapping. The resolver supplies the complete mapping
from input IDs to values at qualified submission.

`device.IAppsLXLifecycle(blockID, action, owner, requestID)` drafts activation,
deactivation or deletion of an existing iApps LX workload block. Plan
deletion after deactivation has been acknowledged and the block is unbound.

Each method returns a draft without I/O. Load and preview it before qualifying
or submitting through the transaction methods below.
`adaptor.RunForRequest(ctx, requestID)` finds the admitted run by its request ID after a restart.


## Change a device

```go
// Start a change, and set the ratio of one member. These steps do not use the device.
tx, err := device.Transaction("change-1")
defer tx.Close()
err = tx.Set(pool, []string{"members", "/P/web1:8443", "ratio"}, native.Integer(5))

// Read the pool as it is now, and show what changes.
err = tx.Load(ctx)
preview, err := tx.Preview()

// Write to the device, and wait for the result.
outcome, err := tx.Commit(ctx)
defer outcome.Close()

// Give the member its old ratio again.
reverted, err := outcome.Revert(ctx)
```

| Method | I/O | What it does |
|---|---|---|
| `Set`, `Clear`, `Pending`, `Add`, `Delete`, `Converge`, `Secret` | No | Edits. `Set` refuses a null: use `Clear`. |
| `Stored`, `Preview`, `Check` | No | The stored form as JSON, the preview, and each problem |
| `Load` | Yes | Reads the baseline of each object that the edits name |
| `Qualify` | Yes | Reads the footprint again and checks it. No effect. |
| `Submit` | Yes | Qualifies, admits, and returns the `Run` without a wait |
| `Commit` | Yes | Submits, then waits for the `Outcome` |
| `Prepare` | Yes | Locks, runs each step before the switch, and returns a `Prepared` |
| `SetHoldLimit` | No | Sets how long a prepared transaction waits for the program |
| `SetOwner` | No | Changes objects for an owner. A claim of another owner is a blocker. |
| `SetAudit` | No | Audits on recovery by default, or after every commit with `always`. |
| `Run` | No | The run, from admission |
| `Fail`, `Err` | No | Stops the transaction with an error of the program, and returns it. A wrong edit of a [typed object](objects.md#change-an-object) does this. |
| `AcceptIrreversible`, `ForbidIrreversible` | No | Accepts or refuses the steps that have no inverse |
| `AcceptOrdered` | No | Accepts a plan that runs as ordered groups |
| `Activation` | No | Sets how the change of an owner that traffic uses goes into effect |

- `Converge` makes each managed field have its desired value. A nil `managed`
  manages exactly the fields that you give. `native.Pending(source)` is a value
  that another resource gives later. `Qualify` refuses the transaction with the
  code `bigip.preview.pending` until a later edit gives it.
- `Secret` puts a `secret.SecretToken` in a field. Only the driver gets the value.
  A run that wrote a secret cannot go back: `Revert` gives
  `bigip.revert.irreversible`.
- `Preview.Irreversible` lists each step that has no inverse, such as a delete
  whose fields a create cannot give back, or a secret that no record gives
  back. `Submit` and `Commit` refuse such a plan with
  `bigip.qualify.irreversible` until `AcceptIrreversible`. After
  `ForbidIrreversible`, they refuse it with `bigip.call.irreversible`, also
  after an accept.
- With more than one driver, a change that no single driver carries runs as
  ordered groups, each in its own native transaction, not as one switch.
  `Preview.Groups` lists each `Group`: its `Driver` and its `Keys`. The list is
  empty when one driver carries the whole change. `Submit`, `Commit` and
  `Prepare` refuse groups with `bigip.plan.ordered` until `AcceptOrdered`.
- `Activation(key, mode)` sets how the change of a WAF policy or an access
  profile that traffic uses goes into effect: `"copy"` stages a copy and
  switches to it, and `"in-place"` runs the store and the apply before the
  switch. `Preview.InPlace` lists each owner that changes in place. Another
  mode is an error of the class `invalid`. An activation for another kind is
  the blocker `bigip.activation.kind`.
- `Preview.Warnings` lists what the plan cannot check and the program should.
  A warning blocks nothing.
- `Device.Restore(stored)` makes a transaction from the stored form, also in
  another process. `Qualify` reads the device again.
- A transaction has one user at a time. A second call at the same time gets
  the code `bigip.transaction.busy`.

## Adopt objects for an owner

```go
// Read the pool, and let a person examine it.
review, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{pool}})

// Record that the application shop owns the pool. The call fails if the pool changed after the
// review. It writes to the journal, and not to the device.
claims, err := device.Adopt(ctx, []native.Key{pool}, native.Adoption{
	Owner: "shop", Managed: []string{"members"}, Actor: "ops", Approval: "CHG-1", Expected: review,
})

// A change of the pool must now name its owner.
err = tx.SetOwner("shop")

// Show the claims. A key without a claim gives nil.
found, err := device.Claims([]native.Key{pool})

// End the claim. The pool stays on the device.
gone, err := device.Relinquish(ctx, []native.Key{pool}, "shop", "ops", "CHG-2")
```

- `Adopt` records a `Claim` of each object in the journal. It does not write
  to the device. All claims are written, or none.
- With `Expected`, each object must be as that view read it. Otherwise the code
  is `bigip.adopt.changed`, of the class stale. The view keeps the view of the
  library for this: `View.Close` frees it early.
- A claim of another owner is a preview blocker and a commit error:
  `bigip.ownership.other`, of the class conflict. A transaction without an
  owner changes only objects that have no claim.
- `Relinquish` ends the claims and leaves the objects in place. An object
  without a claim gives `bigip.ownership.none`.
- A `Claim` has `Authority`, `Key`, `Owner`, `Managed`, `Revision` (or nil),
  `Digest`, `Actor`, `Approval` and `At`.

## Prepare, then switch

```go
// Do each step before the switch, and wait. Nothing changes for the traffic yet. If the
// program does not continue in two minutes, the library stops the change.
tx.SetHoldLimit(2 * time.Minute)
prepared, err := tx.Prepare(ctx)
defer prepared.Close()

// Do the other work of the change here. The library keeps the locks.

// Switch the traffic to the new configuration. To stop, call prepared.Stop instead.
outcome, err := prepared.Commit(ctx)
```

- `Prepare` locks the footprint, runs each step before the switch, and stops
  before it. The status of the run is `prepared`. The handle renews the locks
  until `Commit`, `Stop`, its `Close` or the hold limit.
- `Prepared` has `Run`, `Preview`, `Commit` and `Stop`. `Commit` sends the
  switch and waits for the `Outcome`. `Stop` aborts before the switch, gives up
  the locks, and returns the status `stopped`.
- `Commit` or `Stop` uses the handle up. A second use gets the code
  `bigip.prepare.done`, of the class conflict.
- `SetHoldLimit` sets how long the run waits for the program before it aborts.
  The library counts whole seconds, so a part of a second counts as one second.
- `Close` without a commit or a stop lets the locks expire, and the hold limit
  aborts the run.

`Run` has `ID`, `Status`, `Outcome` and `Stop`. `Adaptor.Run(ctx, id)` finds a run
by its ID, also from another process. `Adaptor.Recover(ctx)` continues each run of
the journal that has no final outcome. `Outcome` has `Committed`, `Attempt`, `Run`,
`Revert`, `AcceptIrreversible`, `ForbidIrreversible` and `AcceptOrdered`. The
last three apply to the revert.

## Waits and contexts

Go has no async form. Each call that does I/O blocks, and takes a
`context.Context`. Use goroutines for concurrency.

- The end of the context ends the wait, and never the run. The call returns a
  `*native.WaitError`. It unwraps to the error of the context, so
  `errors.Is(err, context.DeadlineExceeded)` and `errors.Is(err, context.Canceled)`
  work.
- After admission, the run continues. `WaitError.Run` has its ID when it was
  known, and `tx.Run()` gives the run later. Call `run.Outcome(ctx)` to wait again.
- `run.Stop(ctx)` is the one way to stop a run.
- A context that ended before the call starts no work. No run starts, and the
  library sends nothing.
- Each wait has a call of the library. The deadline of the context is the limit
  of the call, and the end of the context cancels it. The C call then returns at
  once, on the goroutine of the wait. It holds no Go memory after it returns.
- `context.Background()` has no deadline and no `Done` channel. With it, the
  work runs in line on the goroutine of the wait, with no limit.
- `Open`, `Adaptor.Run`, `Adaptor.Recover`, `Run.Status` and `Run.Stop` also
  take a context, and obey it in the same way.

## Your exchange

```go
// The library calls this function for each request.
exchange := transport.ExchangeFunc(func(ctx context.Context, request *transport.Request) (*transport.Response, error) {
	// Add the credentials and a time limit. Do not follow a redirect.
	return &transport.Response{Status: 200, Header: header, Body: body}, nil
})

// The value true says that the function verifies the certificate of the device.
connection, err := native.Exchange(exchange, true)
driver := native.RestDriver{Connection: connection}
```

- `transport.Exchange` is an interface that you own. `transport.ExchangeFunc`
  makes one from a function.
- Send each request one time. An error says that there is no answer, so the
  result is not known.
- Do not log or keep the body of a request, because it can contain a secret. The
  library overwrites it after `Send` returns.
- The library calls the exchange, the resolver and the credentials function in
  a goroutine of their own. A panic or `runtime.Goexit` there never crosses the
  library. The call settles one time, with no answer.
- The registration holds the exchange, the resolver and the credentials
  function with a `runtime/cgo.Handle`, until the library frees its last copy.
- `FixtureDevice.Send` answers a request of the library, so a `FixtureDevice` is
  a `transport.Exchange`. A test exchange can give each request to the fixture.
- With a context that has a deadline or a `Done` channel, the library calls the
  exchange on a thread of its own. After the wait ends, an admitted run
  continues and calls the exchange again.

## Handles

`Connection`, `Adaptor`, `Device`, `Transaction`, `Run`, `Outcome` and
`FixtureDevice` hold memory of the library. Call `Close` when you no longer need one. A finaliser frees
a handle that you forgot, and does no I/O. A handle that another handle gave stays
usable after `Close` of its parent. A draft that you close without a submit is
discarded. A run continues after `Close` of its handle.

## Errors

Each failure is an error of the taxonomy in the package `bigip`.

```go
// Write to the device, and select what to do after a failure.
_, err := tx.Commit(ctx)
var doubt *bigip.InDoubtError
switch {
case errors.As(err, &doubt):
	// The device possibly has the change. Keep the identifier of the run, and do not send
	// the change again.
	keep(doubt.Run)
case errors.Is(err, bigip.ErrLostRace):
	// Another program changed the object first.
	planAgain()
case errors.Is(err, bigip.ErrStale):
	// The object changed after the load.
	loadAndPlanAgain()
case bigip.Retryable(err):
	// The device got no change, for example because it was busy.
	retryLater()
}
```

- `*bigip.Error` has the fields: `Code`, `Class`, `Message`, `Retry`, `Delivery`,
  `Winner`, `Run`, `NativeStatus` and the whole `Record`. Each class has a
  sentinel, such as `bigip.ErrNotFound`, and `errors.Is` matches it through wraps.
- `*bigip.RefusedError` is a change that the device refused. It unwraps to its
  `*bigip.Error`.
- `*bigip.InDoubtError` says that an effect was possibly applied. It unwraps only
  to `bigip.ErrInDoubt`, so it never matches a class or a timeout. `LastAttempt()`
  gives the cause.
- `*bigip.PartialError` has no `Unwrap`. `Outcomes()` gives each item.
- `bigip.Retryable(err)` is the one retry question. It is false for an error in
  doubt, a partial error, the classes `integrity` and `internal`, and a class that
  this version does not know.
- An unsupported error also matches `errors.ErrUnsupported`, and a cancelled error
  also matches `context.Canceled`.

## Read device statistics

`Device.Statistics(ctx, view, kind)` returns samples joined to the loaded view
and diagnostics for unmatched rows and refused values. The object reference
retains its parent when it has one. Values use the same integer and text
types as observations. `TimeUnixNS` and `Epoch` are nil when unknown.
A `TmctlDriver` can participate in the driver order alongside REST or tmsh.

## Drafts of a typed model

`View.Model` gives the typed objects of a view, with their links.
`model.Draft.ResultView` gives the projected view, including edits that fail
validation. `model.Draft.Preview` gives ordered steps or the reason they are
blocked. Both work offline with an archive-backed view.
