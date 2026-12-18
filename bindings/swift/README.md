# Swift binding

`BigipControl` is a SwiftPM package for the front door of the library: open an
adaptor, get a device, load a view, and change objects through a transaction.
It calls the [C ABI](../c/bigip/control.h). It uses Swift 6 language mode with
strict concurrency.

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
another directory, set one of these variables:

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
import BigipControl

let adaptor = try await Adaptor.open(profiles: ["east-a": .rest(myDriver)])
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
| `Adaptor` | `open(profiles:providers:) async throws`, `device(_:)`, `run(_:) async throws`, `recover() async throws` |
| `Device` | `authority`, `key(kind:path:)`, `load(kind:keys:follow:whole:) async throws`, `transaction(requestID:)`, `restore(_:)` |
| `Transaction` | Edits: `set`, `clear`, `pending`, `add`, `delete`, `converge`, `secret`, `edit { }`. Pure: `stored()`, `preview()`, `check()`. I/O: `load`, `qualify`, `submit`, `commit`, `prepare`. The property `run`. |
| `Run` | `id`, `status()`, `outcome()`, `stop()`, all `async throws` |
| `Outcome` | `committed`, `attempt`, `run`, `revert() async throws` |
| `View`, `Observation`, `Field`, `Key`, `Preview`, `Change` | Value types. Access does no I/O. |
| `Value`, `Field.State`, `Desired` | Enums with associated values. `Value` and `Desired` accept literals. |
| `Profile` | `.fixture(_:)`, `.rest(_:)`, `.rest(verifiesTLS:_:)`, `.archive(name:content:)` |
| `Providers` | `.inMemory`, `.journal(_:)`, `secrets(_:)` |
| `RestDriver`, `SecretResolver` | `Sendable` protocols. A function also makes one. |
| `BigipError` | One case for each type of the taxonomy, with an `ErrorDetail` |
| `FixtureDevice` | A device in memory, for tests |

- An edit, `stored()`, `preview()` and `check()` are sync and do no I/O.
- `add` takes values. `converge` takes `Desired`, which can also be `.null` or
  `.pending(source)`.
- `edit { }` is a result builder of `Edit` values. It applies the edits in
  order, and stops at the first edit that fails.

## Calls and cancellation

- Each I/O call is `async throws`. Swift has no sync form.
- Each I/O call runs the sync C call on its own thread, never on the
  cooperative pool. The task waits on a continuation.
- A cancellation of the task stops the wait at once, and the call throws
  `CancellationError`. The call continues on its thread. After the admission,
  the run continues, and `tx.run` has it. `run.outcome()` gives the outcome
  later.
- If the task is cancelled before the call starts, the call does not start,
  and nothing is sent.
- If the task is cancelled after the call starts and before the admission,
  the request does not stop. Read `tx.run` to know if it was admitted. Refer to
  [limits](#limits).
- The binding gives no limit to a wait. Use a task group with a timer to stop
  a wait.

## Callbacks

- A driver and a resolver are `Sendable`. A sync or an async function
  satisfies each protocol.
- The library calls a callback on the thread of a wait or on a thread of the
  library. That thread waits while the function runs as a task on the global
  concurrent executor. The function does not run on an actor of the program.
  If it needs an actor, it goes to that actor itself.
- An error that the function throws is no answer. For a driver, the library
  reports that the result is not known. For a resolver, the library reports
  that the resolver failed.
- A resolver gives `nil` when the store does not have the secret.
- The library keeps the context of each function with a retain, and releases
  it after its last use.
- A driver that verifies the certificate of the device sets `verifiesTLS`. The
  library sends a secret only through such a driver.
- In a test driver, `FixtureDevice.answer(_:)` writes the answer of the fixture
  for the request. Return its result from `send` for the same request.

## Errors

- Each type of the taxonomy is a case of `BigipError`, with an `ErrorDetail`:
  `catch BigipError.inDoubt(let detail)`.
- `ErrorDetail` has `code`, `errorClass`, `message`, `retry`, `delivery`,
  `retryable`, `run`, `attempt`, `winner`, `nativeStatus` and `record`. The
  `record` of a partial error has each outcome, as JSON.
- `preview().blockers` and `check()` give a list of `BigipError`.

## Limits

- The C ABI has no token to stop a wait. Only a limit in milliseconds stops
  it. Thus a cancellation before the admission stops the wait, but not the
  request.
- The C ABI has no scan, watch or progress stream. Thus the binding has no
  `AsyncSequence` yet.
- The C ABI has no way to read an answer that a driver wrote. Thus the
  response of `FixtureDevice.answer(_:)` is good only as the return of `send`
  for the same request.
- The binding supports macOS 15 and later. It does not yet have a test on
  Linux.
