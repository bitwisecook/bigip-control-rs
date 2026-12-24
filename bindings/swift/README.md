# Swift binding

`BigipControl` is a SwiftPM package for the front door of the library: open an
adaptor, get a device, load a view, and change objects through a transaction.
It calls the [C ABI](../c/bigip/control.h). It uses Swift 6 language mode with
strict concurrency.

The package has one target and one library for each layer:

| Target | Layer | Contents |
| --- | --- | --- |
| `BigipErrors` | errors | `BigipError`, `ErrorDetail` and `ErrorOutcome` |
| `BigipTransport` | transport | `Connection`, `Exchange`, `Request`, `Response`, `Header` and `FixtureDevice` |
| `BigipSecret` | secret | `SecretToken`, `SecretLookup` and `SecretResolver` |
| `BigipDriver` | driver | `Driver`, `RestDriver`, `TmshDriver`, `TmctlDriver`, `ArchiveDriver`, `ArchiveFormat`, `TmuiDriver` and `DriverOrder` |
| `BigipAdaptor` | adaptor | `Adaptor`, `Device`, `Transaction`, `Run`, the views and the values |
| `BigipModel` | model | The generated structs of each kind |

Import each target that you use.

[Layers](../../docs/design/layers.md) ·
[Async calls](../../docs/design/async-calls.md) ·
[Retries and errors](../../docs/design/errors.md#swift)

## Build

1. Build the static library of the C ABI:

   ```sh
   cargo build -p bigip-control-c
   ```

   The library is `target/debug/libbigip_control_c.a`. To stop the linker
   warnings about the macOS version, set `MACOSX_DEPLOYMENT_TARGET=15.0` for the
   build.

2. Build and test the package:

   ```sh
   cd bindings/swift
   swift build
   swift test
   ```

The package finds the library in `target/debug` of this repository. To use
another directory, set one of these variables. The
[installed package](../../docs/build-bindings.md#install-from-a-bundle) has the
library in its `lib` directory, and needs only the first one for another library:

| Variable | Directory of the library |
| --- | --- |
| `BIGIP_CONTROL_LIB_DIR` | This directory |
| `CARGO_TARGET_DIR` | `debug` in this directory |

The target `CBigip` is a module map over [`bigip.h`](../c/bigip.h). It links
`bigip_control_c` with `-L`, which is an unsafe flag. SwiftPM accepts an unsafe
flag only in a root package or a dependency by path. Thus a consumer must
depend on the binding by path.

## Use

```swift
import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport

let https = try Connection.https("bigip.example:443", account: "admin")   // no I/O, no password
let providers = Providers.inMemory.credentials { authority, account in try await vault.password(authority, account) }
let adaptor = try await Adaptor.open(["east-a": try RestDriver(https)], providers: providers)
let device = try adaptor.device("east-a")                 // no I/O
let pool = try device.key(kind: "ltm/pool", path: "/P/checkout")
let view = try await device.load(keys: [pool])
let ratio = view[pool]?.part("/P/web1:8443")?.field("ratio")?.value?.integer

let tx = try device.transaction(requestID: "change-1")    // no I/O
try tx.set(pool, ["members", "/P/web1:8443", "ratio"], to: 5)
do {
    let outcome = try await tx.commit()
    _ = try await outcome.revert()
} catch BigipError.inDoubt(let detail) {
    print("keep the run \(detail.run ?? "")")
} catch is CancellationError {
    _ = try await tx.run?.outcome()                       // the run continued
}
```

[The consumer](Examples/Consumer/Sources/Consumer/main.swift) is a separate
package that depends on the binding by path. It runs this flow on the fixture
device:

```sh
cd bindings/swift/Examples/Consumer
swift run
```

## API

| Type | Contents |
| --- | --- |
| `Adaptor` | `open(_:providers:) async throws`, with one driver or a list of drivers for each authority, `device(_:)`, `run(_:) async throws`, `recover() async throws` |
| `Device` | `authority`, `key(kind:path:)`, `load(kind:keys:follow:whole:) async throws`, `statistics(_:kind:) async throws`, `transaction(requestID:owner:)`, `restore(_:)`. Ownership: `adopt(_:owner:managed:actor:approval:expected:)`, `claims(_:)`, `relinquish(_:owner:actor:approval:)`, all `async throws`. |
| `Key` | `kind`, `name`, `parent`, `part(kind:name:)`, which gives the key of a part, such as a member of a pool, for `add` and `delete`. No I/O. |
| `Transaction` | Edits: `set`, `clear`, `pending`, `add`, `delete`, `converge`, `secret`, `edit { }`. Pure: `stored()`, `preview()`, `check()`, `acceptIrreversible()`, `forbidIrreversible()`, `acceptOrdered()`, `activation(_:_:)`. I/O: `load`, `qualify`, `submit`, `commit`, `prepare`. `setHoldLimit(_:)`. The property `run`. |
| `Prepared` | `run`, `preview`, `commit()`, `stop()`, both `async throws`. Commit or stop uses it up. |
| `Run` | `id`, `status()`, `outcome()`, `stop()`, all `async throws`. The `cause` of a `RunStatus` is the error that says why the run did not commit or is in doubt, or what a revert did not find. |
| `Outcome` | `committed`, `attempt`, `run`, `acceptIrreversible()`, `forbidIrreversible()`, `acceptOrdered()`, `revert() async throws` |
| `View`, `Observation`, `Field`, `Key`, `Preview`, `Change`, `SourceDifference`, `Claim` | Value types. Access does no I/O. |
| `Value`, `Field.State`, `Desired` | Enums with associated values. `Value` and `Desired` accept literals. |
| `Connection` | The transport to one authority. It holds no password. `.https(_:account:verifyTLS:)`, `.https(_:account:ca:)`, `.ssh(_:account:knownHosts:)`, `.shellOverRest(_:)`, `.asmShell(_:)`, `.file(_:)`, `.bytes(name:content:)`, `.fixture(_:)`, `.exchange(_:)`, `.exchange(verifiesTLS:_:)`, `withAccount(_:)`. All throw. |
| `CaCertificates` | Your own certificate authorities for `.https(_:account:ca:)`: `.file(_:)` or `.pem(_:)`. Without them, the certificate of a device must come from a public authority. The certificate must have the name or the address that you connect to in its subject alternative name. The certificate that a new BIG-IP makes for itself normally does not have it. |
| `RestDriver`, `TmshDriver`, `ArchiveDriver` | Drivers of the adaptor over a connection: `RestDriver(_:tmui:)`, `TmshDriver(_:tmui:asm:shell:)`, `ArchiveDriver(_:format:passphrase:)`. The passphrase is the `SecretToken` of an encrypted UCS, and the resolver of the providers gives its value when the first read opens the file. The base class is `Driver`. |
| `TmctlDriver` | `TmctlDriver(_:)` over a shell connection. Pair with a REST or tmsh configuration driver. |
| `TmuiDriver` | `TmuiDriver(_:)` over HTTPS. It is only the `tmui` option of a REST or tmsh driver. |
| `Providers` | `.inMemory`, `.journal(_:)`, `secrets(_:)`, `credentials(_:)` |
| `Exchange`, `SecretResolver` | `Sendable` protocols. A function also makes one. |
| `BigipError` | One case for each type of the taxonomy, with an `ErrorDetail` |
| `FixtureDevice` | A device in memory, for tests. `addPortal(_:)` and `locks` test a prepared transaction. |

- An edit, `stored()`, `preview()` and `check()` are sync and do no I/O.
- `try await device.statistics(view, kind: "ltm/virtual")` joins statistics to a view loaded from
  that device. Each sample includes the full object key, source and exact `Value` entries by
  statistic ID. Unknown counter epoch and time are `nil`. A known `timeUnixNanoseconds` is
  decimal text. `Statistics` reports unjoined rows and refused fields.
- `add` takes values. `converge` takes `Desired`, which can also be `.null` or
  `.pending(source)`.
- `edit { }` is a result builder of `Edit` values. It applies the edits in
  order, and stops at the first edit that fails.

## Adopt objects for an owner

```swift
let review = try await device.load(keys: [key])
let claims = try await device.adopt([key], owner: "shop", managed: ["members"],
                                    actor: "ops", approval: "CHG-1", expected: review)
let tx = try device.transaction(owner: "shop")
```

- `adopt` records a `Claim` of each object in the journal. It does not write
  to the device. All claims are written, or none.
- With `expected`, each object must be as that view read it. Otherwise the code
  is `bigip.adopt.changed`, `BigipError.stale`.
- A claim of another owner is a preview blocker, and `commit()` throws
  `BigipError.conflict` with `bigip.ownership.other`. A transaction without an
  owner changes only objects that have no claim.
- `claims(_:)` gives the claim of each key, or `nil`, from the journal.
  `relinquish` ends the claims and leaves the objects in place. An object
  without a claim gives `bigip.ownership.none`.

## Typed objects

The library `BigipModel` has the generated structs of each kind of the
catalogue, with one namespace for each module, such as `Ltm`.
[`Kinds.swift`](Sources/BigipModel/Kinds.swift) has the rules.

```swift
import BigipAdaptor
import BigipModel

let key = try device.key(kind: Ltm.Pool.kind, path: "/P/checkout")
let view = try await device.load(keys: [key])
let pool = try Ltm.Pool(view[key]!)
let mode = try pool.loadBalancingMode                    // String?
let ratio = try pool.members["/P/web1:8443"]?.ratio      // Int64?

let tx = try device.transaction()
let edit = try Ltm.PoolEdit(tx, key)
try edit.set(descriptionValue: "checkout")
try edit.members["/P/web1:8443"].set(ratio: 5)
try edit.clearDescription()
```

- Reads and edits do no I/O, so they are sync. Only the load and the commit
  wait.
- `init` throws `BigipError.invalid` for an observation or a key of another
  kind.
- A field is `nil` when it is not set or is null. A field that the load did
  not read throws `BigipError.notLoaded`, with the code
  `bigip.view.not-loaded`. An absent value never looks empty.
- A link is its name, and an address or an endpoint is its text. A field of
  parts is a dictionary from each name to the struct of the part.
- An edit has a `set(field:)` and a `clear` function for each field that a
  program can change. A field that the device sets has neither.
- The namespaces `Transaction` and `Task` have the names of other types. Write
  `BigipAdaptor.Transaction` or `Swift.Task` in a file that imports both.

[The test](Tests/BigipModelTests/KindsTests.swift) uses the pool and its
members with the fixture device. After a change of the catalogue,
`bigip-control-generate swift bindings/swift/Sources/BigipModel` writes the
sources again.

## Calls and cancellation

- Each I/O call is `async throws`. Swift has no sync form.
- Each I/O call runs the sync C call on its own thread, never on the
  cooperative pool, with a `bigip_call` of the C ABI. The task waits on a
  continuation.
- A cancellation of the task calls `bigip_call_cancel`. The wait stops at once,
  and the call throws `CancellationError`, never a `BigipError`.
- Before the admission, the cancellation ends the request. Nothing is sent,
  and `tx.run` stays `nil`. If the task is cancelled before the call starts,
  the call does not start.
- After the admission, the run continues, and `tx.run` has it.
  `run.outcome()` gives the outcome later.
- The binding gives no limit to a wait. To stop a wait at a limit, cancel its
  task with a timer, for example in a task group. It is a cancellation, with
  the same rules.

## Callbacks

- An exchange, a resolver and a credentials function are `Sendable`. A sync
  or an async function satisfies each protocol.
- The credentials function gives the password of an account on an authority
  at each login, or `nil`. A `nil` or a thrown error fails the login with
  `bigip.credentials.failed`. With no function, a login fails with
  `bigip.credentials.none`.
- The library calls a callback on the thread of a wait or on a thread of the
  library. That thread waits while the function runs as a task on the global
  concurrent executor. The function does not run on an actor of the program.
  If it needs an actor, it goes to that actor itself.
- An error that the function throws is no answer. For an exchange, the library
  reports that the result is not known. For a resolver, the library reports
  that the resolver failed.
- A resolver gives `nil` when the store does not have the secret.
- The library keeps the context of each function with a retain, and releases
  it after its last use.
- An exchange that verifies the certificate of the device sets `verifiesTLS`.
  The library sends a secret only through such an exchange.
- In a test exchange, `FixtureDevice.answer(_:)` sends the request to the
  fixture, and gives its answer as a `Response`. Return it from `send`.

## Errors

- Each type of the taxonomy is a case of `BigipError`, with an `ErrorDetail`:
  `catch BigipError.inDoubt(let detail)`.
- `ErrorDetail` has `code`, `errorClass`, `message`, `retry`, `delivery`,
  `retryable`, `run`, `attempt`, `winner`, `nativeStatus` and `record`. The
  `outcomes` of a partial error gives the name and the error of each item.
- `preview().blockers` and `check()` give a list of `BigipError`.
- `preview().irreversible` gives each step that has no inverse as a `BigipError`. Commit refuses them with `bigip.qualify.irreversible` until `acceptIrreversible()`.
- A list of drivers, such as `["east-a": [try TmshDriver(ssh), try RestDriver(https)]]`, reaches one device through more than one driver, in this order. A live list may include tmctl alongside its configuration drivers. A configuration read uses the next driver only when the one before it did not send. A write goes through the first driver that carries the whole change. When no driver carries it, it runs as ordered groups, each in its own native transaction, and `preview().groups` lists them. Commit refuses them with `bigip.plan.ordered` until `acceptOrdered()`.
- When two drivers give a field differently, the first driver in the list wins. `Observation.sources` gives the driver of each field that another driver gave, and `sourceOf(_:)` the driver of one field. `Observation.differences` and `View.differences` give the values of the other drivers.
- `activation(key, "in-place")` changes a WAF policy or an access profile that traffic uses before the switch, with no copy, and `preview().inPlace` lists it as a `BigipError`. `"copy"` stages a copy and switches to it.
- `preview().warnings` gives what the plan cannot check and the program should, as a list of `BigipError`. A warning blocks nothing.

## Limits

- The C ABI has no scan, watch or progress stream. Thus the binding has no
  `AsyncSequence` yet.
- The binding supports Linux, and macOS 15 and later.
