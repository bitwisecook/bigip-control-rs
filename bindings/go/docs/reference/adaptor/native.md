# Go front door: adaptor, device, view and transaction

[Go adaptor](index.md) · [Go manual](../../index.md) · [Source](../../../adaptor/native/doc.go)

The package `adaptor/native` opens an adaptor, gives the device of an authority,
loads objects into a view, and changes them through a transaction. A
transaction gives a durable run and its outcome. The package runs the library in
this process through cgo.

## Which calls need the package

Use `adaptor/native` for operations that hold a session, a transaction or a run.

| Need | Package | cgo |
|---|---|---|
| `Open`, `Device`, `Load`, `Transaction`, `Run`, `Outcome` | `adaptor/native` | Yes |
| `RestDriver.Inspect`, `TmshDriver.Read`, `TmshWriter`, `Drivers.PreviewEstate`, timing and connection samples | `adaptor/native` | Yes |
| Your `transport.Exchange` for a connection | `transport` (the interface), `adaptor/native` (the connection) | Yes |
| Plans of an estate from saved observations, the model drafts, the profile decoders | `bigip.Client` | Yes |
| The error taxonomy: `bigip.Error`, `bigip.Retryable` | `bigip` | No |

The SDK needs a C compiler and `libbigip-control.a`. It finds the library in
`adaptor/native`, or in a folder of `CGO_LDFLAGS`, for example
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
adaptor, err := native.OpenDrivers(ctx, map[string]native.Driver{
	"east-a": native.RestDriver{Connection: https},
	"lab":    native.ArchiveDriver{Connection: lab},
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

Pass one driver per authority to `OpenDrivers`. Use a list to set the order
and a cache to keep recent observations. These wrappers can nest.

```go
ordered := native.NewListDriver(native.Ordered,
    native.TmshDriver{Connection: shell}, native.RestDriver{Connection: https})
cached := native.NewCachedDriver(ordered, native.CacheOptions{
    MaxAge: 5 * time.Minute, MaxBytes: 64 << 20,
})
adaptor, err := native.OpenDrivers(ctx, map[string]native.Driver{"east-a": cached}, providers)
```

A read uses the next driver only when the previous one did not send. The first
driver that can carry the whole change writes it. If the list must split a
change into groups, call `Transaction.AcceptOrdered` before submitting.
Existing `Open` calls with a `native.Drivers` map still use ordered entries.
Set `Name` on a driver if an authority has two drivers of one type. A view gives the
name as the source, and errors and the journal have it. A recovery needs the name that the run had.
[See the shared driver tree and cache rules](../../../../../docs/design/api/adaptor.md#trees-of-drivers).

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
  `bigip.credentials.none`. `Open` gives the function to each connection of
  the adaptor. If another open adaptor uses the connection with its own
  function, `Open` fails with `bigip.credentials.shared`: close that adaptor,
  or make a new connection.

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

`Device.Load` reads fresh evidence. Use `Device.LoadKept(ctx, options, time.Minute)`
for a display or query that can use an earlier observation. The maximum age
must satisfy both that call and the driver's cache limit. Transaction baselines,
qualification, readback and recovery use fresh evidence.

`Estate.Load` reads the same objects from every device of the adaptor, some at the same time. A
device that fails has its error in place of its view. Each device answers. `Estate.LoadKept`
permits cache answers within an age, as `Device.LoadKept` does.

`Device.Names(ctx, "ltm/pool")` reads the key of each object without its settings, and
`Device.NamesKept` permits a cache answer. `View.ReadAt` gives the time of the oldest answer in
a view. `Device.Caches` gives the entries, hits and misses of each cache. A cache does not see a
change by another program, so call `Device.ClearCaches` after such a change.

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

### Find workload associations

Use `Estate.WorkloadAssociations` with `native.LookupWorkload` to find
objects linked to a provider-qualified workload, or `native.LookupObject`
to find workloads linked to a native key on one estate authority. Use a
part key to retain the parent when looking up a pool member.

```go
lookup := native.LookupWorkload(native.WorkloadID{
    Provider: "registry",
    Name:     "checkout",
})
report, err := site.WorkloadAssociations(ctx, lookup, observeRegistry)
```

Supply an `AssociationResolver` such as `observeRegistry` to read your
registry, naming rules, or observed object descriptions. It receives the
exact lookup and the caller's context. Honour the context to stop provider
I/O. Cancellation releases the SDK wait even if a resolver returns later.
Resolver failures retain their cause for `errors.Is` and `errors.As`.

The report owns the original selector and source observations. Each source
has its own revision and optional partial-coverage reason. A partial source
with no rows may lack a revision. Each row has an optional ambiguity
reason. Multiple definite matches are possible. Association evidence gives
navigation context without granting write authority.

### Review and commit an estate stage

`estate.Stage(options)` creates a stage for existing transaction drafts.
Add each draft with `stage.UseDraft(draft)`. Save `stage.ID()` and keep the
journal. `stage.Preview(ctx)` gives the traffic guarantee and the checked
participant plans in switch order. Check each plan's blockers before you
prepare the stage.

`stage.Commit(ctx)` prepares and switches the stage. To stop before the
decision, call `stage.Prepare(ctx)` first. The prepared handle has
`Commit(ctx)` and `Stop(ctx)` methods. Either commit method returns the
participant names, original run IDs, committed flags and any attempt or
audit evidence. A false committed flag means the run did not make the change.

If the commit reports a partial outcome, use `errors.As` to inspect
`*bigip.PartialError`. After a lost reply, an ended wait or an
`*native.EstateStageResultError` from commit, read the original stage with
`estate.StageStatus(ctx, id)` and a fresh context. Check the decision and
participant phases before proceeding. Keep the original journal and stage ID.
See [Recover a checked change](../../errors-and-recovery.md) for the wait
and recovery rules.

`estate.WorkloadStage(options)` compiles a native document into an ordered
stage. Under the `hold` policy, `options.ConfigSync` can attach manual sync
groups to their writers. List the writer in the stage's authority order and
give the complete writer and receiver inventory in `Before`. Configure a
protected tmsh driver for every peer. `AcceptReceivingSave` authorizes the
receiver to persist changes and `TrafficGroup` identifies the floating group
for the active-member readiness check.

`stage.PreviewTyped(ctx)` returns the prior peer evidence with the participant
plans and the workload approval for `CommitApprovedTyped`.
`CommitTyped` returns the same typed outcomes for an unapproved commit.
The established `Preview`, `Commit` and `CommitApproved` methods still
return JSON. `stage.PreviewConfigSync(ctx)` reads just the prior group
evidence. A reopened stage with the same options can `Recover` by readback after an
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

### Review an onboarding deployment

These reads change nothing, and their results have no secret value.

- `device.OnboardingExtension(ctx)` gives the version and the schema range of the
  installed extension. A device without it gives a `NotFoundError`.
- `device.OnboardingPreview(ctx, document)` gives the scope of a deployment.
  `PossibleRestores` is nil if the last declaration is not known.
- `device.OnboardingChanges(ctx, document)` gives `Now` and `After` for each native
  field that the declaration sets.
- `device.OnboardingTask(ctx, id)` gives one observation of a task.

```go
// Show each entry that the deployment removes, makes or changes outside the declaration.
preview, err := device.OnboardingPreview(ctx, document)
if err != nil {
    return err
}
for _, effect := range preview.SideEffects {
    fmt.Println(effect)
}
```

### Install and remove extension packages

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


### Review an AS3 tenant

The declaration owns the entire named tenant partition. Drafting performs no
device I/O. Comparison requires write permission because AS3 can record its
comparison state on the device. Review the preview before admitting a run.

```go
// Put an AS3 declaration for one tenant in a draft. This sends nothing to the device.
draft, err := device.AS3Workload(document, "Shop", "payments", requestID)
if err != nil {
    return err
}
defer draft.Close()
// Read the present state of the tenant, and show what the declaration would change.
if err := draft.Compare(ctx); err != nil {
    return err
}
preview, err := draft.Preview()
```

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
- `run.Stop(ctx)` requests a safe stop. Check the
  [returned status](../../errors-and-recovery.md#read-a-run-status) to see
  if recovery is still needed.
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

## Read RRD history

Use `RestDriver.RRDHistory(ctx, providers, query)` to sample device-wide
CPU, TMM memory, throughput, or connections. Set `profile.RRDQuery.Start`
and `End` to an absolute, whole-second window, with the start exclusive and
the end inclusive. `ResolutionSeconds` requests an archive resolution.
The result includes the observed interval when the returned rows establish
one, the verified physical member and build, and the UTC read start time.

The device login needs access to its REST shell utility. The context
controls the wait. The result owns its rows and remains valid after the
connection closes. A nil cell represents an unknown consolidated value.
An observed zero has a non-nil cell with the value zero.

## Drafts of a typed model

`View.Model` gives the typed objects of a view, with their links.
`model.Draft.ResultView` gives the projected view, including edits that fail
validation. `model.Draft.Preview` gives ordered steps or the reason they are
blocked. Both work offline with an archive-backed view.

## Read audit and LTM log evidence

Use `native.NewLogReader` with the verified origin of the native file the host
follows. Feed chunks of at most 16 KiB. The result owns its origin, receipt
time and evidence, so it remains valid after `Close`.

```go
// Name the log and the device that it comes from.
logs, err := native.NewLogReader(native.LogOrigin{
    Source: native.LogAudit, Authority: "site", Member: "machineId:lab",
    Version: "21.1.0.4", Build: "0.0.3",
})
if err != nil {
    return err
}
defer logs.Close()
// Give the next part of the log. The reader keeps a line that is not complete.
batch, err := logs.Push(chunk, time.Now())
```

Use a fresh device read to establish state. After a disconnect, use
`logs.Interrupted` to discard the partial record and obtain a gap. Reconcile
the affected source before resuming at the beginning of a record. Receipt
times are reported in UTC at millisecond precision.

## Export original RRD files

Call `Device.RRDArchive` with a `profile.RRDOrigin` containing the configured
authority, appliance member, version, build and boot identifier. A
`profile.RRDArchiveRequest` selects the dataset and maximum byte count.
Implement `native.RRDArchiveProvider` with one qualified appliance connection.
`Origin` observes that connection, and `Copy` writes the original file in
bounded chunks and returns its consistency evidence and SHA-256 digest.

The export returns owned bytes and a checked receipt. The wait honours
context cancellation and closes the writer against late writes. The
provider receives the context to stop its own I/O. It must open the
canonical source, confirm stable snapshot semantics on the appliance, and
stop on a write error. Use the REST history sampler for consolidated rows.

## Refresh selected inventory collections

Capture a fixed plan with `native.RestDriver.InventorySet`. A set keeps its
connection to the verified member. Pass the affected collection scopes to
`Refresh`, for example after an audit event. The set rereads those projections
with their original row budgets and publishes one revision after they all
succeed. A failed or cancelled refresh leaves the previous revision available.

```go
// Read the pools of Common, and keep them in a set.
set, err := driver.InventorySet(ctx, providers, native.InventoryRequest{
    Authority: "east-a", Kind: "ltm/pool", Partition: "Common",
    Fields: []string{"description"}, PageSize: 100, MaxRows: 1000,
})
if err != nil {
    return err
}
defer set.Close()

// Read the same pools again.
scope := native.InventoryScope{Kind: "ltm/pool", Partition: "Common"}
if err := set.Refresh(ctx, scope); err != nil {
    return err
}
// A snapshot does not change, also when the set reads again.
snapshot, err := set.Snapshot(ctx)
if err != nil {
    return err
}
defer snapshot.Close()
```

Use `Snapshot` to scan or follow links in a pinned view, and `Projection` to
inspect a single collection and its capture time. Both are local. A snapshot
and its scans can outlive the set. Each continuation belongs to its original
scan. Check coverage separately before inferring absence.
