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
| Your `http.RoundTripper` for the older adaptor calls | `transport/native` | Yes |
| `adaptor.New`, the estate, the model drafts, the profile decoders | The bridge | No |
| The error taxonomy: `bigip.Error`, `bigip.Retryable` | `bigip` | No |

The package needs a C compiler and `libbigip-control.a`. It finds the library in
the folder of `transport/native`, or in a folder of `CGO_LDFLAGS`, for example
`CGO_LDFLAGS=-L/opt/bigip/lib`. Without cgo the package has only its value types,
so a program that calls `Open` does not compile.

## Open an adaptor

```go
adaptor, err := native.Open(ctx, native.Profiles{
	"east-a": native.REST(driver, true),
	"lab":    native.Archive("lab.ucs", content),
}, native.Providers{Journal: "/var/lib/shop/journal", Secrets: resolver})
if err != nil {
	return err
}
defer adaptor.Close()
device, err := adaptor.Device("east-a")
```

- `REST(driver, verifiesTLS)` uses your `Driver`. Set `verifiesTLS` only if the
  driver verifies the certificate of the appliance. The library sends a secret
  only through such a driver.
- `Archive(name, content)` reads a UCS or an SCF file. It is read-only.
- `Fixture(device)` uses iControl REST of a `FixtureDevice` in memory, for
  tests. `FixtureTmsh(device)` uses tmsh of the same device.
- `Ordered(parts...)` reaches one device through more than one driver, in this
  order, such as `Ordered(REST(driver, true), FixtureTmsh(lab))`. A read uses
  the next driver only when the one before it did not send. A write goes
  through the first driver that carries the whole change. A part is REST or
  tmsh: an archive is the error `bigip.profile.drivers`.
- An empty `Journal` keeps the journal in memory, until the process ends.
- `Secrets` is a `secret.SecretResolver`. The driver calls it just before the
  send. Use `secret.SecretResolverFunc` for a function.

## Load a view

```go
pool, err := device.Key("ltm/pool", "/P/checkout")
view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{pool}, Follow: []string{"monitor"}})
observed, ok := view.Get(pool)
mode, ok := observed.Field("load-balancing-mode")
for _, part := range observed.Parts() { // the members
	ratio, _ := part.Observation.Field("ratio")
	fmt.Println(part.Name, ratio.Value)
}
```

`Device.Key` checks the catalogue kind, and does no I/O. A view never changes,
and access does no I/O. A field has a state: `Known`, `Null`, `Unset`, `Unread` or
`Opaque`. Examine the state before you use the value. A `Value` is a tagged
value: text, integer, flag, address, endpoint or list.

With an `Ordered` profile, the first driver in the order of the profile gives
`Observation.Source`. When two drivers give a field differently, the first
driver wins.

- `Observation.SourceOf(name)` gives the driver of a field.
- `Observation.Sources()` gives the driver of each field that another driver
  gave, because the first driver does not give it.
- `Observation.Differences()` gives each field that another driver gives with a
  different value: each other driver and its `Field`, as a `SourceField`.
- `View.Differences()` lists each such field as a `SourceDifference`: `Key`,
  `Field`, `Kept` (or nil), `Source` and `Others`.

## Change a device

```go
tx, err := device.Transaction("change-1")
defer tx.Close()
err = tx.Set(pool, []string{"members", "/P/web1:8443", "ratio"}, native.Integer(5))
err = tx.Load(ctx)
preview, err := tx.Preview()
outcome, err := tx.Commit(ctx)
defer outcome.Close()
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
| `Run` | No | The run, from admission |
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
- With an `Ordered` profile, a change that no single driver carries runs as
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
- `Device.Restore(stored)` makes a transaction from the stored form, also in
  another process. `Qualify` reads the device again.
- A transaction has one user at a time. A second call at the same time gets
  the code `bigip.transaction.busy`.

## Adopt objects for an owner

```go
review, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{pool}})
claims, err := device.Adopt(ctx, []native.Key{pool}, native.Adoption{
	Owner: "shop", Managed: []string{"members"}, Actor: "ops", Approval: "CHG-1", Expected: review,
})
err = tx.SetOwner("shop")
found, err := device.Claims([]native.Key{pool}) // nil for a key without a claim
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
tx.SetHoldLimit(2 * time.Minute)
prepared, err := tx.Prepare(ctx)
defer prepared.Close()
// Do the other work of the change. The locks stay.
outcome, err := prepared.Commit(ctx) // or prepared.Stop(ctx)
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

## Your driver

```go
driver := native.DriverFunc(func(ctx context.Context, request *native.Request) (*native.Response, error) {
	// Add the credentials and a time limit. Do not follow a redirect.
	return &native.Response{Status: 200, Header: header, Body: body}, nil
})
```

- `Driver` is an interface that you own. `DriverFunc` makes one from a function.
- Send each request one time. An error says that there is no answer, so the
  result is not known.
- Do not log or keep the body of a request, because it can contain a secret. The
  library overwrites it after `Send` returns.
- The library calls the driver and the resolver in a goroutine of their own. A
  panic or `runtime.Goexit` there never crosses the library. The call settles one
  time, with no answer.
- The registration holds the driver and the resolver with a `runtime/cgo.Handle`,
  until the library frees its last copy.
- `FixtureDevice.Send` answers a request of the library. A test driver can give
  each request to the fixture.
- With a context that has a deadline or a `Done` channel, the library calls the
  driver on a thread of its own. After the wait ends, an admitted run continues
  and calls the driver again.

## Handles

`Adaptor`, `Device`, `Transaction`, `Run`, `Outcome` and `FixtureDevice` hold
memory of the library. Call `Close` when you no longer need one. A finaliser frees
a handle that you forgot, and does no I/O. A handle that another handle gave stays
usable after `Close` of its parent. A draft that you close without a submit is
discarded. A run continues after `Close` of its handle.

## Errors

Each failure is an error of the taxonomy in the package `bigip`.

```go
_, err := tx.Commit(ctx)
var doubt *bigip.InDoubtError
switch {
case errors.As(err, &doubt):
	keep(doubt.Run) // the run ID; never send again
case errors.Is(err, bigip.ErrLostRace):
	planAgain()
case errors.Is(err, bigip.ErrStale):
	loadAndPlanAgain()
case bigip.Retryable(err):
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

## Older names

| Older name | The one way |
|---|---|
| `model.Draft.Plan` | `model.Draft.Preview` offline, or `Transaction.Preview` |

The older name stays for one minor version, with a `Deprecated` comment.
`adaptor.New` stays without a deprecation: `Open` has no profile for the
built-in REST and SSH drivers yet.
