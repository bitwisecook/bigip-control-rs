# Async calls in the bindings

This page is part of the [design](workspace.md). It is a proposal. [Sync and async calls](layers.md#sync-and-async-calls) gives the split between the two kinds of call, and the form of each language. This page gives the detail for Python, Java, Kotlin, JavaScript and TypeScript.

[Layers](layers.md) · [Object model](object-model.md) · [Retries and errors](errors.md) · [Public API](api/README.md)

## Rules for every language

1. **A property never does I/O.** A loaded view answers at once. A link that is not loaded raises `NotLoaded`, with the call that loads it: `follow` for the link, or `extend` for its kind. Both are async.
2. **Two forms only for the objects that do I/O.** These are the adaptor, the transaction, the prepared transaction and the outcome, which can `revert`. Views, objects, edit handles, plans and errors are the same in the sync and the async API.
3. **Strict results, lenient inputs.** An async call always returns the one future type of its language. A function of the program that the library calls can be sync or async: a driver, a secret resolver, an [estate function](estate-languages.md).
4. **The scheduler of the caller.** A result arrives on the scheduler of the caller: the asyncio loop, the main thread of Node, an `Executor` in Java, or the dispatcher of the coroutine. Code of the program never runs on a thread of the core.
5. **Cancellation:**
   - Before the library sends anything, a cancellation is the usual cancellation of the language.
   - During the switch of a [virtual transaction](layers.md#the-commit-point-is-a-switch), the library holds a cancellation until the device answers, up to the deadline. It records the outcome on `tx.outcome` and in the journal, and then gives the cancellation of the language. Thus a cancelled commit is almost never in doubt.
   - During an apply, a cancellation stops the wait at once. The device completes the apply on a staged copy, and the journal keeps the receipt. After a cancellation, `abort` removes what the prepare staged, and a second cancellation does not stop it. See [long waits](layers.md#long-waits-deadlines-and-cancellation).
   - When the deadline of the library passes after an effect was possibly delivered, the call gives `InDoubtError`.
   - Python and Kotlin need their cancellation to propagate, so the library never changes it into another error.
6. **Close.** The adaptor and the transaction have an async close, and a transaction that ends without a commit aborts. If the program does not close them, a finaliser releases the native memory, the session on the device expires, and the library gives a warning. A finaliser never does I/O.
7. **Concurrency.** A view is safe in more than one task and thread. A transaction has one owner, and a second concurrent user gets an error. Calls in parallel to one device wait at the limit of the core for each device. They are not refused.
8. **Streams.** A scan in pages, a watch and the progress of a commit use the async iteration of the language.

## Python

```python
async with AsyncAdaptor.open(profile) as adaptor:
    async with asyncio.TaskGroup() as group:                 # all devices in parallel
        loads = [group.create_task(adaptor.load(d, "ltm/virtual")) for d in devices]
    async with adaptor.transaction(device) as tx:            # an exception aborts
        vs = tx.edit(view.ltm.virtuals["/Common/dns"])       # sync: no I/O
        vs.destination = ltm.Destination(ip_address("1.1.1.1"), port=53)
        async with asyncio.timeout(30):
            outcome = await tx.commit()
    async for page in adaptor.scan(device, "ltm/pool"):
        ...
```

- **Names.** `AsyncAdaptor` and `AsyncTransaction` are in the same package as `Adaptor` and `Transaction`, as in httpx and psycopg. A module can import both, and the name tells which form it is.
- **The loop of the call.** Each call gets the running loop when it starts, makes an asyncio future, and releases the GIL. The core completes the future with `call_soon_threadsafe`. Thus any loop works, such as uvloop, or a new loop for each test.
- **Trio.** The binding does not support trio directly. Trio code uses the sync API with `trio.to_thread.run_sync`.
- **The sync API in a running loop.** The sync API refuses to run in a thread that has a running loop, as `asyncio.run` does. It would stop the loop, and it would deadlock with an async driver of the program that needs the loop.
- **Drivers of the program.** A driver is a `Protocol` with `async def` or `def` methods. The core runs a coroutine on the loop of the call that needs it. The async API runs a sync driver with `asyncio.to_thread`, so it does not stop the loop.
- **Cancellation.** The library never catches `asyncio.CancelledError` without raising it again, because `TaskGroup` and `asyncio.timeout` need it. The switch runs under `asyncio.shield`.
- **Types.** The stubs give `async def`, `AsyncIterator` and `Self`, so a type checker tells the two forms apart.
- **Version.** The minimum is Python 3.11, for `TaskGroup`, `asyncio.timeout` and `except*`. The [errors](errors.md#python) use `except*` for `PartialError`.

## Java

```java
try (var adaptor = Adaptor.open(profile);                    // blocking: suits virtual threads
     var tx = adaptor.transaction(device)) {                 // close() aborts without a commit
    var vs = tx.edit(view.ltm().virtuals().get("/Common/dns"));
    vs.setDestination(new Destination(InetAddress.getByName("1.1.1.1"), 53));
    var outcome = tx.commit();
}

CompletableFuture<Outcome> outcome = asyncAdaptor.transaction(device)
    .thenCompose(tx -> { /* edits */ return tx.commit(); });
```

- **Java 21.** The minimum is Java 21, for virtual threads, sealed exceptions, records and the pattern `switch`.
- **Two forms.** The blocking `Adaptor` is the main form, because with virtual threads blocking code is usual Java again. `AsyncAdaptor` returns `CompletableFuture`, for code with callbacks or reactive streams.
- **The wait is in Java.** A virtual thread in a JNI call stays on its carrier thread. Thus a blocking native call in each virtual thread uses all the carriers. Each JNI call returns at once and completes a Java future later. The blocking API calls `join`, so the virtual thread parks. It removes the `CompletionException`, so the program catches `InDoubtException` directly.
- **The future.** The binding returns a subclass of `CompletableFuture`:
  - `cancel` cancels the call in the core. A plain `cancel(true)` does not stop the work.
  - It completes on an `Executor` that the program can set. The default makes a virtual thread for each task. Thus a `thenApply` of the program never runs on a thread of the core.
- **Interrupts.** An interrupt of a blocking call cancels it, as rule 5 says, and keeps the interrupt flag.
- **Streams.** A sync scan gives a `Stream<T>` that the program closes with try-with-resources. An async scan gives a `Flow.Publisher<T>`, which Reactor, RxJava and Mutiny can use.
- **Drivers of the program.** A driver can block, and the core runs it on a virtual thread. Or it can return a `CompletionStage`.
- **Null.** The API has JSpecify `@NullMarked`, so Kotlin knows which values can be null.

## Kotlin

```kotlin
coroutineScope {
    val views = devices.map { async { adaptor.load(it, "ltm/virtual") } }.awaitAll()
}
adaptor.transaction(device) {                    // a suspend block; an exception aborts
    edit(virtual).destination = Destination(InetAddress.getByName("1.1.1.1"), 53)
    plan().forEach(::println)
    commit()
}
adaptor.scan(device, "ltm/pool").collect { page -> /* ... */ }   // Flow<Page>
```

- **A small module.** `bigip-control-kotlin` uses the async API of Java. A `suspend fun` calls `CompletionStage.await()`, and the cancellation of the coroutine cancels the future, and with it the call in the core. A scan is a `Flow`. The switch and the abort run in `withContext(NonCancellable)`.
- **Properties.** Java has record-style accessors such as `destination()`, which are not Kotlin properties. The catalogue generates a `var` extension property for each field of an edit handle, and a `val` for each field of an object. Thus `vs.destination = …` is usual Kotlin, and Java keeps its style.
- **Functions of the program.** A driver, a resolver and an estate function can be `suspend`. The module changes each into a `CompletionStage` in the scope of the adaptor.
- **Structured concurrency.** Parallel loads use `coroutineScope` and `async`. A failure cancels the other loads of the scope.

## JavaScript and TypeScript

```ts
await using adaptor = await Adaptor.open(profile);
await using tx = adaptor.transaction(device);        // Symbol.asyncDispose aborts without a commit
tx.edit(view.ltm.virtuals.get("/Common/dns")).destination = new Destination("1.1.1.1", 53);
const outcome = await tx.commit({ signal: AbortSignal.timeout(30_000) });
for await (const page of adaptor.scan(device, "ltm/pool")) { /* ... */ }
```

- **Always a Promise.** Each I/O method returns `Promise<T>`, never `T | Promise<T>`. Only inputs accept `Awaitable<T>`.
- **A separate sync entry.** `bigip-control/sync` is for Node only, and accepts the drivers of the library only. A driver of the program runs on the main thread. A sync call that waits on the main thread for that driver can never complete, so the type of the sync adaptor does not accept one.
- **Cancellation.** Each I/O call accepts `{ signal }`. Before the send, the promise rejects with `signal.reason`, as `fetch` does. During the switch, the library holds the abort, as rule 5 says. After an effect was possibly delivered, the deadline gives `InDoubtError`.
- **Close.** `Symbol.asyncDispose` gives `await using`. TypeScript 5.2 and later compiles it for an older Node. Plain JavaScript without it uses `try` and `finally` with `await tx.abort()`.
- **Node.** The native module uses async work of Node-API and thread-safe functions. Results arrive on the main thread, and the event loop never blocks.
- **Browser.** WASM has no threads. The core runs its futures on the microtask queue, with the binding that is not `Send`, as the [public API](api/README.md#signature-conventions) permits. The decryption of a large archive stops the page, so the browser client can run the core in a web worker, with the same API.

## What changes in the bindings now

| Now | Change |
|---|---|
| JavaScript: a read gives a value with a library driver and a Promise with a `CustomRestDriver` | The async API always gives a Promise. The sync entry accepts only library drivers. |
| JavaScript: each access to a field of a `ManagedObject`, such as `Pool.members`, is a new read | A property reads the loaded view. A read is an explicit async call. |
| Python: `requires-python >=3.10`, built for `abi3-py310` | Python 3.11 |
| Java: no async API | `AsyncAdaptor` with `CompletableFuture`, and the blocking API waits in Java |
| Kotlin: the estate page only | `bigip-control-kotlin` over the async API of Java |

## Open questions

- **Trio and anyio.** Support them directly only if users ask. The sync API in a thread works now.
- **`StructuredTaskScope` in Java.** Use it in the examples when it is final.
