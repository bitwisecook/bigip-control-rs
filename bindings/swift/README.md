# Swift binding

[Getting Started](docs/getting-started.md) · [Read and change a pool](docs/core-workflow.md) · [Errors and recovery](docs/errors-and-recovery.md)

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
| `BigipDocument` | document | The generated classes of AS3, DO, FAST, iApps and Declarative API documents |
| `BigipApplication` | application | The offline release plan and its traffic targets |
| `BigipEstate` | estate | Read-only previews with native steps and failed-read diagnostics |

Import each target that you use.

[Layers](../../docs/design/layers.md) ·
[Async calls](../../docs/design/async-calls.md) ·
[Retries and errors](../../docs/design/errors.md#swift)

## Estate, workloads and onboarding

- [Estate definition](../../docs/design/estate-definition.md) explains device
  placement, HA groups and DNS authorities. Use `Estate.preview` to compare a
  manifest with its drivers. Use the adaptor for checked writes on one device.
  Grouped execution requires a binding with an estate executor.
- [Application schema](../../docs/design/application-schema.md) defines a
  workload. [Checkout](../../docs/design/checkout-workload.md) links the workload
  to its LTM and DNS objects. Swift can read and change supported native
  objects through the adaptor. Create a `ReleasePlan` before connecting to an
  estate. [Run both read-only examples](docs/getting-started.md#estate-plan-and-preview).
- [Device onboarding](../../docs/design/device-onboarding.md) covers first
  contact, native setup, Declarative Onboarding and readiness for an estate.
  Swift can configure supported objects on a managed device.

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
import BigipModel
import BigipTransport

// Connect to the device with HTTPS. The connection does not contain the password.
let https = try Connection.https("bigip.example:443", account: "admin")

// This function gives the password when the library must log in.
let providers = Providers.inMemory.credentials { authority, account in
    try await vault.password(authority, account)
}
let adaptor = try await Adaptor.open(["east-a": try RestDriver(https)], providers: providers)
let device = try adaptor.device("east-a")

// Read one pool. After this step, the view and its objects do no I/O.
let view = try await device.load(Ltm.Pool.named("/P/checkout"))
let pool = try view.object(Ltm.Pool.self, named: "/P/checkout")
print(try pool.members["/P/web1:8443"]?.ratio ?? 1)

// Change the ratio of one member. The edit does not send the change.
let tx = try device.transaction(requestID: "change-1")
try tx.edit(pool) { $0.members["web1:8443"].ratio = 5 }

do {
    // Send the change, and then set the old value again.
    let outcome = try await tx.commit()
    _ = try await outcome.revert()
} catch BigipError.inDoubt(let detail) {
    // The change might have reached the device. Keep the original run ID.
    print("keep the run \(detail.run ?? "")")
} catch is CancellationError {
    // Keep an admitted run ID for a task that is still active.
    print("resume run \(tx.run?.id ?? "-")")
}
```

[The consumer](Examples/Consumer/Sources/Consumer/main.swift) is a separate
package that depends on the binding by path. It runs this flow on the fixture
device:

```sh
cd bindings/swift/Examples/Consumer
swift run Consumer
swift run CertificatePath ../../../../fixtures/tls-path/backup.ucs /Shop/checkout
```

## API

| Type | Contents |
| --- | --- |
| `Adaptor` | `open(_:providers:) async throws`, with one driver or a list of drivers for each authority, `device(_:)`, `run(_:) async throws`, `recover() async throws` |
| `Device` | `authority`, `load(_:follow:whole:partial:)` with structs or names, `load(kinds:keys:follow:whole:partial:)`, `loadKept`, `names(_:)`, `namesKept(_:maxAgeMilliseconds:)`, `identity()`, `access()`, all `async throws`, `key(kind:path:)`, `caches()`, `clearCaches()`, `statistics(_:kind:) async throws`, `transaction(requestID:owner:)`, `restore(_:)`. Ownership: `adopt(_:owner:managed:actor:approval:expected:)`, `claims(_:)`, `relinquish(_:owner:actor:approval:)`, all `async throws`. |
| `Key` | `kind`, `name`, `parent`, `part(kind:name:)`, which gives the key of a part, such as a member of a pool, for `add` and `delete`. No I/O. |
| `Transaction` | Edits: `set`, `clear`, `pending`, `add`, `delete`, `converge`, `secret`, `edit { }`. Pure: `stored()`, `preview()`, `check()`, `acceptIrreversible()`, `forbidIrreversible()`, `acceptOrdered()`, `activation(_:_:)`. I/O: `load`, `qualify`, `submit`, `commit`, `prepare`. `setHoldLimit(_:)`. The property `run`. |
| `Prepared` | `run`, `preview`, `commit()`, `stop()`, both `async throws`. Commit or stop uses it up. |
| `Run` | `id` is synchronous. `status()`, `outcome()` and `stop()` are `async throws`. The `cause` of a `RunStatus` is the error that says why the run did not commit or is in doubt, or what a revert did not find. |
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
// Read the object and examine it before you make the claim.
let web = Ltm.Pool.named("/Common/web")
let review = try await device.load(web)

// Claim the members of the pool. The call fails if the pool changed after the read.
let claims = try await device.adopt([web.ref], owner: "shop", managed: ["members"],
                                    actor: "ops", approval: "CHG-1", expected: review)

// Use the same owner for each later change.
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

## Objects and links

The library `BigipModel` has a struct for each kind of object, with one namespace for each
module, such as `Ltm.Virtual` and `Sys.FileSslCert`. Each field is a property with the type of
its value, and each link is a property that gives the other object. Only `device.load` reads.

The program
[`CertificatePath`](Examples/Consumer/Sources/CertificatePath/main.swift) goes from a virtual
server to the certificate and the key of its client SSL profiles. This is its main part:

```swift
// Load the virtual servers and all the objects on the two paths.
let view = try await device.load(
    Ltm.Virtual.self, follow: ["profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"])
let server = try view.object(Ltm.Virtual.self, named: "/Shop/checkout")

// Use only the client SSL profiles, because they hold the certificates for clients.
for profile in try server.profiles.objects(Ltm.ProfileClientSsl.self) {
    for entry in try profile.certKeyChain {
        // A nil shows that the profile does not have a certificate or a key.
        guard let certificate = try entry.cert, let key = try entry.key else { continue }

        // Compare the public key of the certificate with the public key of the key.
        print(try certificate.serialNumber ?? "-", try certificate.matches(key))
    }
}
```

| Call | Result |
| --- | --- |
| `view.object(Ltm.Virtual.self, named:)` | The object of a name. `BigipError.notFound` if the device does not have it |
| `view.find(Ltm.Virtual.self, named:)` | The same, or nil if the device does not have it |
| `view.all(Ltm.Virtual.self)` | Each object of a kind. An empty array is a proof that the device has none |
| `view.object(key)` | The object of a key of any kind, as `any BigipObject` |
| `Ltm.Virtual.named(_:)` | The name of an object. It needs no view, and the object does not have to exist |

The paths of `follow` have the catalogue names of the fields. A followed link reads every object
of the target's kind.

### Values

| Value on the BIG-IP | Swift type |
| --- | --- |
| Text | `String?` |
| Integer | `Int?` |
| `enabled` or `disabled`, `yes` or `no` | `Bool?` |
| One word of a list | An enum of the struct, such as `Ltm.Pool.ServiceDownAction`. `unrecognised` has a word of a later version |
| An integer or a word, such as `indefinite` | `NumberOrWord?`, which also takes literals |
| Date and time | `Date?` |
| Address, address with port, network | `Address?`, `Endpoint?` and `IPNetwork?`, each with its route domain |
| Destination of a monitor, such as `*:80` | `ProbeTarget?` |
| Monitor rule | `MonitorRule?` |

A nil always means that the field is not set on the device. When the view does not have the
value, the property throws, such as `BigipError.notLoaded` for a field that the load did not
read. The enum case for the word `none` is `none_`, because `none` is also the nil of Swift.

### Links and parts

- `server.defaultPool` follows the link, and `server.defaultPoolLink` is the link itself. It has
  the `name` of the target, `isLoaded` and `error`.
- A field with many links is a `Links`, a collection of `Link`. `objects()` follows them all, and
  `objects(Ltm.ProfileClientSsl.self)` follows only the links to one kind. `names` gives only the
  names.
- The parts of an object, such as the members of a pool, are a collection. `pool.members[name]`
  gives one part, and `parent` gives the object of a part. `server.profilesEntries` gives the
  profiles with their settings.
- `certificate.usedBy` gives the objects with a link to the certificate. If `isComplete` is false,
  the load did not read every kind that can have such a link.
- Each object is a `BigipObject`. `switch object { case let pool as Ltm.Pool: … }` selects a kind.

### Changes

```swift
try tx.edit(pool) { pool in
    // Set some fields. The compiler makes sure that each value has the correct type.
    pool.description = "checkout"
    pool.serviceDownAction = .reset

    // Give one field its default.
    pool.slowRampTime = nil

    // Change one member, and remove one. A name without a partition is in the partition of
    // the pool.
    pool.members["web1:80"].ratio = 5
    pool.members.remove("web2:80")
}

// Set the pool of a virtual server. A name is sufficient, and an object is also correct.
try tx.edit(server) { $0.defaultPool = Ltm.Pool.named("/Common/web") }

// Create a pool, and delete one.
try tx.add(Ltm.Pool.named("/Common/new")) { $0.description = "new" }
try tx.delete(Ltm.Pool.named("/Common/old"))
```

- An edit holds only changes. A property that the block did not set gives nil: read the values
  from the object.
- If the block throws, or a value is not correct for its field, the draft does not change.
- A field that the device sets has no property in an edit. A secret field takes a `SecretToken`.

The tests [`LinksTests`](Tests/BigipModelTests/LinksTests.swift) and
[`KindsTests`](Tests/BigipModelTests/KindsTests.swift) show each call. After a change of the
catalogue, `bigip-control-generate swift bindings/swift/Sources/BigipModel` writes the sources
again. Do not edit them.

## Deploy an AS3 tenant or an application of FAST

`device.as3Workload` plans one tenant of an AS3 declaration as a transaction. The
declaration is JSON text. AS3 owns the full partition of the tenant, and deletes each
object that is there and not in the declaration. Call `compare()` before the preview:
only a comparison on the device shows what AS3 changes.

```swift
// Make a transaction for the tenant. This step does not use the device.
let change = try device.as3Workload(declaration, tenant: "Shop", owner: "example-shop")

// Compare the tenant with the device, and show each object that AS3 makes, changes or deletes.
try await change.compare()
for item in try change.tenantReviews().flatMap(\.changes) {
    print(item.effect.text, item.key)
}
```

For FAST, `device.fastRender` renders a template, and `device.fastWorkload` plans the
application. AS3 deploys it with the other applications of the tenant. The
[example](Examples/Consumer/Sources/As3Tenant/main.swift) has all the steps. The
[guide](../../docs/guides/managed-appliance.md) has the rules for secrets, a
lost reply and an undo. A deployment needs a lab record for the exact versions of
AS3 and of BIG-IP.

## Read an AS3, FAST or DO document

The library `BigipDocument` has a namespace for each engine: `As3`, `Onboarding` (DO), `Fast`, `Iapps`, `IappsLx`
and `DeclarativeApi`. Each block of a document is an object of its class, and each property has its type. No
call here uses a device.

```swift
import BigipDocument

// Read the declaration, and show what does not follow the types of AS3.
let declaration = try As3.parse(json)
for finding in declaration.findings { print(finding) }

// Find each HTTPS service, in all tenants and applications, and follow its link to a pool.
for service in declaration.all(As3.ServiceHttps.self) {
    switch try service.pool {
    case .block(let pool): print("\(pool.node): \(try pool.loadBalancingMode.text)")
    case .device(let link): print("on the device: \(link)")
    default: print("no pool")
    }
}
```

- A property has the same name as in the document. A name that Swift needs has `_` at its end: `class_`.
- A property that is not there gives its default, or `nil`. `block.node.isGiven("label")` tells if the document gives it.
- A read of a value of a wrong type throws `BigipError.invalid`, and a read of a link to nothing throws `BigipError.notFound`.
- `node` has the place of a block: `path`, `name`, `parent`, `json` and `usedBy`. `tenant.objects.of(As3.Application.self)` has the objects of one class with free names.
- A property with values of more than one form is a `DocumentValue`. Its documentation names the forms.
- `link.find(in: view)` gives the object of a `DeviceLink` in a view that you loaded.
- `block.object` of a DO document, and `resource.object` of a Declarative API document, is the native object that the block sets.
- `As3.parse(json, as: As3.Pool.self)` reads one block that is not in a whole document.

[Example](Examples/Consumer/Sources/As3Service/main.swift)

## Calls and cancellation

- Each I/O call is `async throws`. Swift has no sync form.
- Each I/O call runs the sync C call on its own thread, never on the
  cooperative pool, with a `bigip_call` of the C ABI. The task waits on a
  continuation.
- A cancellation of the task calls `bigip_call_cancel`. The wait stops at once,
  and the call throws `CancellationError`, never a `BigipError`.
- Before admission, cancellation ends the request without an admitted run
  or a device write. Qualification can already have made device reads. If
  the task was cancelled before the call starts, the call does not start.
- After the admission, the run continues, and `tx.run` has it.
  `run.outcome()` gives the outcome later.
- The binding gives no limit to a wait. To stop a wait at a limit, cancel its
  task with a timer, for example in a task group. It is a cancellation, with
  the same rules.

[Cancel an outcome wait and resume the admitted run](docs/errors-and-recovery.md#cancel-the-wait-after-admission).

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
- `CachedDriver` keeps configuration answers in memory. `load` on a device or an estate always asks the device. `loadKept` and `namesKept` permit an answer within the age limit of the call and of the driver. `names(_:)` reads the names of a kind without the settings. `View.readAt` gives the time of the oldest answer. `caches()` gives a `CacheStatus` for each cache. Call `clearCaches()` after a change by another program. A transaction, a readback and a recovery never use a cache.
- If an authority has two drivers of one type, give one of them another `name`. A view gives the name as the source, and errors and the journal have it. A recovery needs the name that the run had.
- `activation(key, "in-place")` changes a WAF policy or an access profile that traffic uses before the switch, with no copy, and `preview().inPlace` lists it as a `BigipError`. `"copy"` stages a copy and switches to it.
- `preview().warnings` gives what the plan cannot check and the program should, as a list of `BigipError`. A warning blocks nothing.

### Recover after a lost commit reply

Catch `BigipError.inDoubt(let detail)` and keep `detail.run` when it is present.
Open the same run with
`try await adaptor.run(id)` and read `try await run.outcome()`. A
`CancellationError` ends the waiting task. If the run was admitted, get its
handle from `tx.run` and recover it from a new task.

The [Swift exchange fixture](Tests/ErrorMatrix/Sources/ErrorMatrix/main.swift)
uses the [shared error case runner](../tests/test_error_matrix.py). The
`rest-transaction/lost-after-apply` case checks that a lost reply leads to
recovery after one native commit. See the
[shared scenario and diagram](../../docs/guides/binding-workflows.md#recover-after-a-lost-reply).

## Limits

- The C ABI has no scan, watch or progress stream. Thus the binding has no
  `AsyncSequence` yet.
- The binding supports Linux, and macOS 15 and later.
