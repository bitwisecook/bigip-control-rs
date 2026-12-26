# Async calls in the bindings

This page is part of the [design](workspace.md). Its rules are decided, and the [open questions](#open-questions) are at the end. [Sync and async calls](layers.md#sync-and-async-calls) gives the split between the two kinds of call, and the form of each language. This page gives the detail for Python, Java, Kotlin, JavaScript and TypeScript.

[Layers](layers.md) · [Object model](object-model.md) · [Retries and errors](errors.md) · [Public API](api/README.md)

## Rules for every language

1. **A property never does I/O.** A loaded view answers at once. `follow` walks a loaded view and does no I/O. A link that is not loaded raises [`NotLoadedError`](errors.md#one-taxonomy), with the one call that loads it: `device.extend(view, follow=[…])`, which is async.
2. **Two forms only for the objects that do I/O.** `adaptor.device(authority)` and `device.transaction()` do no I/O, so they are sync in both forms, and give the object of their form. The objects with two forms are the adaptor, the appliance, the transaction, the prepared transaction, the run, the outcome, which can `revert`, and the estate snapshot. Views, objects, edit handles, previews and errors are the same in the sync and the async API.
3. **Strict results, lenient inputs.** An async call always returns the one future type of its language. A function of the program that the library calls can be sync or async: a driver, an observation source, a secret resolver, an [estate function](estate-languages.md).
4. **The scheduler of the caller.** A result arrives on the scheduler of the caller: the asyncio loop, the main thread of Node, an `Executor` in Java, or the dispatcher of the coroutine. Code of the program runs on a thread of the core only where its registration permits any thread, as rule 5 says.
5. **Each callback has a declared place.** A registration of a driver, an observation source, a resolver, an evidence provider or an estate function says where the core can call it: on the thread of the caller, on the loop or dispatcher of the language, or on any thread. A pool of threads in the core cannot call a Tcl interpreter, a Ruby thread, an asyncio loop or the JVM unless the registration permits it. The core calls a callback outside its own locks, settles each call one time, and refuses a late answer after close.
   - **One rule for callbacks.** A sync form accepts only sync callbacks, and runs them on the thread that waits. An async form accepts sync and async callbacks.
   - A sync call waits on the thread of its caller. While it waits, it runs the callbacks that must run on that thread, and only those. It does not run other events of the language.
   - A sync call that needs a callback which only a running loop can call, and that loop is the thread that waits, is refused before it starts.
6. **A request, a run and a wait.** The program has the ID of a request before it submits. `submit` returns the handle of a durable run after admission. `commit` is `submit` and then a wait on the run. If the answer to an admission is lost, the request ID finds the same run, so the program never submits again.
7. **A cancellation stops the wait, never the run.**
   - The waiter sees the usual cancellation of its language at once. The library never holds it and never changes it into another error, because Python, Kotlin and JavaScript need it as it is.
   - The core keeps the run, with its own deadline, and records its outcome in the journal. The handle is on the transaction: `tx.run`, from admission. A native cancellation does not carry it, because JavaScript rejects with the `signal.reason` of the caller and the Swift `CancellationError` has no fields. Where the binding gives its own `CancelledError`, the field `run` has it too. `run.status()` and `run.outcome()` find the outcome later, and `adaptor.run(id)` finds the run from another process.
   - A timeout of a wait, such as `asyncio.timeout` or `AbortSignal.timeout`, is a cancellation of the wait, with the native timeout error of the language. It says nothing about the run. A retry helper that catches it and submits again is safe, because the second submit has the same request ID and finds the same run.
   - Before admission, nothing was sent, and `tx.run` is absent. A cancellation then also ends the request.
   - To stop a run, the program calls `run.stop()`. Before the switch, the core aborts and removes what it staged. After a possible submission, the core cannot undo it. It records the request and the outcome, and the program can revert.
   - When the deadline of a run passes after an effect was possibly delivered, the run is in doubt, and its wait gives `InDoubtError`.
8. **Close.** Each object with two forms has one close in each form, which returns nothing. A close before a submit discards the draft. A close of a prepared transaction before its commit stops it: the core aborts and releases its locks. A close after a submit only stops the wait: the run continues, and `run.stop()` is the way to stop it. If the program does not close them, a finaliser releases the native memory, the session on the device expires, and the library gives a warning. A finaliser never does I/O.
9. **Concurrency.** A view is safe in more than one task and thread. A transaction has one owner, and a second concurrent user gets an error. Calls in parallel to one device wait at the limit of the core for each device. They are not refused.
10. **Streams.** A scan in pages, a watch and the progress of a commit use the async iteration of the language. A stream reads only as fast as the program consumes it. When the program stops, the stream closes its cursor. The end of a progress stream stops only that stream, not the run.

## Run admission and caller waits

The admission record separates two timelines. Before admission, the caller
has a request ID and the device may have been read for qualification. After
admission, the core owns a durable run and records its effects in the journal.
The first wait and any later wait observe that same run.

![A draft is checked and admitted. The durable run and its caller's wait then proceed independently.](../../bindings/diagrams/async-commit.svg)

| Event | Caller | Core |
|---|---|---|
| Cancellation ends the request before admission | Returns cancellation | Records no admitted run and sends no native write |
| Cancellation ends the wait after admission | Returns cancellation and can look up the run | Continues the admitted run under its own deadline |
| A run deadline passes after possible delivery | Reports an in-doubt outcome | Records the uncertainty for recovery |

Use a request ID to resolve uncertain admission, and a run handle or its ID
to inspect an admitted change. The [native Python reference](https://bitwisecook.github.io/bigip-control-rs/python-api/api/bigip_control.AsyncTransaction.html#bigip_control.AsyncTransaction.commit)
shows how to cancel and rejoin the wait. The [diagram source](../../bindings/diagrams/async-commit.dot)
is shared with that page.

## Recovering an admitted run

The journal records the operation, its attempts, and evidence from native
interfaces. Save the run ID at admission. A new process can open the same
durable journal with the same authority configuration and use that ID to
find the run. The caller's timeout and the core's run deadline are
independent.

<a id="durable-run-diagram"></a>

![A saved ID finds the journalled run. Status reads the record, outcome can continue the run, and stop asks for a safe end.](../../bindings/diagrams/durable-run.svg)

| Operation | Effect |
|---|---|
| Look up a run or read its status | Reads journal evidence. Status is a point-in-time record of the run and makes no live device read. |
| Get its outcome | Reads a settled result or continues an unfinished run. This may contact the device to verify or complete work. An effect that is still uncertain remains in doubt. |
| Request a safe stop | Can stop before an effect and release preparation resources. If a submission could already have reached the device, a stop cannot undo it. Inspect the returned state. |

`admitted`, `prepared` and `in-doubt` can still change. In `committed`,
a run attempt made the change. In `satisfied`, the intended state was
present without a committed attempt of this run. `not-committed`,
`refused`, `lost-race` and `stopped` are final states. See the cause before
deciding how to proceed.

<a id="durable-run-python-example"></a>

The fixture exercise opens and closes adaptors while retaining the same
journal and simulated device. Both Python APIs can read the original
result. The fixture verifies that the device received one commit.

```sh
python3 bindings/python/examples/adaptor/durable_run.py
```

[Fixture source](../../bindings/python/examples/adaptor/durable_run.py) ·
[Diagram source](../../bindings/diagrams/durable-run.dot) ·
[Python `Run`](https://bitwisecook.github.io/bigip-control-rs/python-api/api/bigip_control.Run.html#run-recovery-example) ·
[Python `AsyncRun`](https://bitwisecook.github.io/bigip-control-rs/python-api/api/bigip_control.AsyncRun.html#async-run-recovery-example)

## Python

```python
async with AsyncAdaptor.open(drivers) as adaptor:
    async with asyncio.TaskGroup() as group:                 # all devices in parallel
        loads = [group.create_task(adaptor.device(a).load("ltm/virtual")) for a in authorities]
    device = adaptor.device("east-a")                        # sync: no I/O
    async with device.transaction() as tx:                   # an exception discards the draft
        vs = tx.edit(view.ltm.virtuals["/Common/dns"])       # sync: no I/O
        vs.destination = ltm.Destination(ip_address("1.1.1.1"), port=53)
        try:
            async with asyncio.timeout(30):
                outcome = await tx.commit()        # submit, then wait
        except TimeoutError:
            if tx.run is None:                     # before admission: nothing was sent
                raise
            outcome = await tx.run.outcome()       # the run continued
    async for page in device.scan("ltm/pool"):
        ...
```

- **Names.** `AsyncAdaptor` and `AsyncTransaction` are in the same package as `Adaptor` and `Transaction`, as in httpx and psycopg. A module can import both, and the name tells which form it is.
- **The loop of the call.** Each call gets the running loop when it starts, makes an asyncio future, and releases the GIL. The core completes the future with `call_soon_threadsafe`. Thus any loop works, such as uvloop, or a new loop for each test.
- **Trio.** The binding does not support trio directly. Trio code uses the sync API with `trio.to_thread.run_sync`.
- **The sync API in a running loop.** The sync API refuses to run in a thread that has a running loop, as `asyncio.run` does. It would stop the loop, and it would deadlock with an async driver of the program that needs the loop.
- **Callbacks.** A driver is a `Protocol` with `async def` or `def` methods. The core runs each coroutine of a callback on the loop of the call that needs it, which that call got when it started. A late answer to a closed loop is dropped. The async API runs a sync callback with `asyncio.to_thread`, so it does not stop the loop. The sync API cannot use an async callback, and refuses one when the adaptor opens.
- **Cancellation.** The library never catches `asyncio.CancelledError` without raising it again, because `TaskGroup` and `asyncio.timeout` need it. The run is in the core, not in a task of the loop, so it continues without `asyncio.shield`.
- **Types.** The stubs give `async def`, `AsyncIterator` and `Self`, so a type checker tells the two forms apart.
- **Version.** The minimum is Python 3.11, for `TaskGroup`, `asyncio.timeout` and `except*`. The [errors](errors.md#python) use `except*` for `PartialError`.

## Java

```java
try (var adaptor = Adaptor.open(drivers);                    // blocking: suits virtual threads
     var tx = adaptor.device("east-a").transaction()) {      // close() discards a draft without a submit
    var vs = tx.edit(view.ltm().virtuals().get("/Common/dns"));
    vs.setDestination(new Destination(InetAddress.getByName("1.1.1.1"), 53));
    var outcome = tx.commit();
}

var tx = asyncAdaptor.device("east-a").transaction();   // no I/O, so no future
CompletableFuture<Outcome> outcome = tx.load()
    .thenCompose(v -> { /* edits */ return tx.commit(); });
```

- **Java 21.** The proposed minimum is Java 21, for virtual threads, sealed exceptions, records and the pattern `switch`.
- **Two forms.** The blocking `Adaptor` is the main form, because with virtual threads blocking code is usual Java again. `AsyncAdaptor` returns `CompletableFuture`, for code with callbacks or reactive streams.
- **The wait is in Java.** A virtual thread in a JNI call stays on its carrier thread. Thus a blocking native call in each virtual thread uses all the carriers. Each JNI call returns at once and completes a Java future later. The blocking API waits with `get`, so the virtual thread parks. It removes the `ExecutionException`, so the program catches `InDoubtException` directly. `join` is not used, because it continues to wait after an interrupt.
- **The future.** The binding returns a subclass of `CompletableFuture`:
  - Each wait has its own future, a view of the run. `cancel` cancels that wait only. `run.stop()` stops the run.
  - It completes on an `Executor` that the program can set. The default makes a virtual thread for each task. Thus a `thenApply` of the program never runs on a thread of the core.
- **Interrupts.** An interrupt stops a blocking wait, as rule 7 says, keeps the interrupt flag, and throws the JDK `CancellationException`, as a cancelled future does. `tx.run` has the handle of the run. A program that needs a limit on a wait uses `orTimeout` on the future of the async form.
- **Streams.** A sync scan gives a `Stream<T>` that the program closes with try-with-resources. An async scan gives a `Flow.Publisher<T>`, which Reactor, RxJava and Mutiny can use.
- **Callbacks.** A driver can block, or return a `CompletionStage`. The core calls it on the `Executor` of its registration, by default a new virtual thread, never on a thread of the core. The native thread that asks for it is attached to the JVM only for the call.
- **Null.** The API has JSpecify `@NullMarked`, so Kotlin knows which values can be null.

## Kotlin

```kotlin
coroutineScope {
    val views = authorities.map { async { adaptor.device(it).load("ltm/virtual") } }.awaitAll()
}
val device = adaptor.device("east-a")
device.transaction {                             // a suspend block; an exception discards the draft
    edit(virtual).destination = Destination(InetAddress.getByName("1.1.1.1"), 53)
    load()                                        // suspend: reads the baseline
    preview().forEach(::println)                  // no I/O
    commit()
}
device.scan("ltm/pool").collect { page -> /* ... */ }            // Flow<Page>
```

- **A small module.** `bigip-control-kotlin` uses the async API of Java. A `suspend fun` calls `await()` on the future of one wait, so the cancellation of the coroutine stops that wait and not the run. A scan is a `Flow`. A short cleanup of local resources can run in `withContext(NonCancellable)`, and no I/O does. It is the one async form of Kotlin, and does not export the Java `AsyncAdaptor`.
- **Properties.** Java has record-style accessors such as `destination()`, which are not Kotlin properties. The catalogue generates a `var` extension property for each field of an edit handle, and a `val` for each field of an object. Thus `vs.destination = …` is usual Kotlin, and Java keeps its style.
- **Callbacks.** A driver, a resolver and an estate function can be `suspend`. The module changes each into a `CompletionStage` in the scope of the adaptor, on the dispatcher of its registration.
- **Structured concurrency.** Parallel loads use `coroutineScope` and `async`. A failure cancels the other loads of the scope.

## JavaScript and TypeScript

```ts
await using adaptor = await Adaptor.open(drivers);
const device = adaptor.device("east-a");             // no I/O
await using tx = device.transaction();               // Symbol.asyncDispose discards a draft without a submit
tx.edit(view.ltm.virtuals.get("/Common/dns")).destination = new Destination("1.1.1.1", 53);
const outcome = await tx.commit({ signal: AbortSignal.timeout(30_000) });
for await (const page of device.scan("ltm/pool")) { /* ... */ }
```

- **Always a Promise.** Each I/O method returns `Promise<T>`, never `T | Promise<T>`. Only inputs accept `Awaitable<T>`.
- **A separate sync entry.** `bigip-control/sync` is for Node only, with the same names. As rule 5 says, it accepts only sync callbacks, and runs them on the thread that waits, inside the native call. An async callback needs the event loop, which the sync call holds, so the types of the sync entry refuse it.
- **Cancellation.** Each I/O call accepts `{ signal }`. An abort stops the wait, and the promise rejects with `signal.reason`, as `fetch` does. The run continues, as rule 7 says, and `tx.run` gives its handle.
- **Close.** `Symbol.asyncDispose` gives `await using`. TypeScript 5.2 and later compiles it for an older Node. Plain JavaScript without it uses `try` and `finally` with `await tx.close()`.
- **Node.** The native module uses async work of Node-API and thread-safe functions. Results and callbacks arrive on the thread of their environment, the main thread or a Worker, and the event loop never blocks. A thread-safe function has a limit, and the module releases it when its environment closes.
- **Browser.** WASM has no threads. The core runs its futures on the microtask queue, with the binding that is not `Send`, as the [public API](api/README.md#signature-conventions) permits. The decryption of a large archive stops the page, so the browser client can run the core in a web worker, with the same API.

## The callback ABI

The C callbacks now prove that the design is possible. The REST hook returns a Boolean and fills a sync answer builder, so `false` can mean a refusal before the send, a cancellation, an answer that is not valid, or a loss after the send. The new ABI replaces this.

- **Typed outcomes.** A transport reports the delivery and a structured problem: not sent, cancelled, answered, answer not valid, or possibly delivered. A resolver reports found, absent, denied, unavailable or cancelled. A failure after the call with no class is possibly delivered, so it never permits a second send of a change.
- **Registration.** Each registration says its place: the thread of the caller, the dispatcher of the runtime, or concurrent. It says who owns its context, which reentrancy it permits, and what occurs at a close with calls pending, a failed registration, a cancellation and a late result. A failed registration releases its context. The core calls user code outside its own locks.
- **Ownership.** An async callback completes a token that the call owns, one time. The sync C answer builder is borrowed for the call only.
- **Versions.** Callback tables have a version, a size and capabilities that both sides negotiate, stable integer values, opaque handles with explicit frees, and buffers with a length. The version of the ABI, the version of the wire schema and the compatibility of the catalogue are independent. Rust code uses Rust traits. A process plugin uses typed messages with a version, and has the same failure, lifetime and authority rules.
- **Limits on both sides.** The provider gets the deadline and the size limit of the admitted call, and the core enforces the limit on each chunk that it accepts. Repeated headers stay as pairs through each conversion. A body has an owner, a rule that says if it can be sent again, and a cleanup for protected input.
- **Control flow of the language stops at the trampoline.** In Python, an interrupt or an exit goes on in Python after Rust returns, and the admitted attempt stays inspectable. In Go, a handler runs in its own goroutine, so `runtime.Goexit` or a panic never crosses Rust frames, and the handler settles one time. In Node, a callback is a bounded async completion, so Rust can suspend work and no OS thread waits for each operation. A completion that nobody reads, or that was cancelled, still returns its permit, and the teardown of the environment is defined.
- **Native sessions first.** Where a binding links Rust, a long-lived native session is the connected path. A compatibility process sends requests and replies through a pipe or a socket, never through a temporary file. The one-request bridge loses the session, repeats the process start and the login, and can lose a receipt when Go cancels by a kill of the process. Raw `invoke` stays under a marked protocol API. A compatibility process for Go without cgo, or a platform without the library, keeps bounded sessions, negotiates the wire version and the capabilities, and gets request IDs, deadlines and advisory cancellation apart from the submissions. Both paths return the same durable run. A native library checks its ABI version when it loads, also in an installed package that finds an old library.

**Tests.** The first async and blocking slice uses one callback fixture, and shows a shutdown with a call that is not complete. The tests also cover a cancellation before admission, after admission but before the handle arrives, after a stage and during the switch; a driver that stalls; a lost reply; a late completion after close; a second waiter; and a restart without the first runtime of the binding. A sync and an async call give equal outcomes for the same observations and run policy. The tests also cover a Go handler that calls `runtime.Goexit` or panics, and a Python interrupt in a callback. Each settles one time, and the admitted attempt stays inspectable.

## What changes in the bindings now

| Now | Change |
|---|---|
| JavaScript: a read gives a value with a library driver and a Promise with a `CustomRestDriver` | The async API always gives a Promise. The sync entry accepts only sync callbacks, as rule 5 says. |
| JavaScript: each access to a field of a `ManagedObject`, such as `Pool.members`, is a new read | A property reads the loaded view. A read is an explicit async call. |
| Python: `requires-python >=3.10`, built for `abi3-py310` | Python 3.11 |
| Java: no async API | `AsyncAdaptor` with `CompletableFuture`, and the blocking API waits in Java |
| Kotlin: the estate page only | `bigip-control-kotlin` over the async API of Java |
| C: a custom REST driver returns a Boolean | Typed outcomes for each callback: not sent, sent with an answer, possibly delivered, cancelled. A resolver gives found, absent, denied, unavailable or cancelled. |
| C: the answer builder appends body bytes. Go uses `io.ReadAll`, and Node uses `arrayBuffer()`. | The core gives the limit to the provider, and enforces it on each chunk |
| Node and Ruby: outgoing headers become a map | Pairs, so repeated headers stay |
| Go: a request with a body has `GetBody`, so a `RoundTripper` can send it again | `GetBody` only where the retry class of the operation permits a second send |
| Node: the native callback holds an OS thread for each operation | Bounded async completions |
| Go, Ruby, JavaScript, TypeScript, the raw clients of C, C++ and Java, and the secret calls of Java use the one-request bridge, as the [bindings](../../bindings/README.md) say | Native sessions; the bridge only as a compatibility process |
| Python, Ruby, Go and JavaScript: some properties read the device | A property reads the loaded view only |
| Java: `ReadSession` with `openSsh`, `openRest` and `openTmshOverRest`, and four checked exceptions | `Adaptor.open(drivers)`, and the unchecked taxonomy |
| Each binding has its own constructor: `Adaptor(driver=)`, `createClient().adaptor`, `Client{}.Adaptor`, `client.adaptor` | `Adaptor.open(drivers)` and `adaptor.device(authority)`, as the [layers](layers.md#what-goes-away) list |
| Browser: a sync `invoke` with `free()` | Promises, and `Symbol.dispose` |
| Ruby: no async form | Sync only. Ruby gets no async form. |

## Open questions

- **Trio and anyio.** Support them directly only if users ask. The sync API in a thread works now.
- **`StructuredTaskScope` in Java.** Use it in the examples when it is final.
- **Language floors.** Python 3.11 is decided. Java 21 is a proposal and a release decision, with tests of the installed package.
