# TypeScript binding

This page is part of the [design](workspace.md). The steward approved it for chunk 9 on 2026-12-24, with the changes that [Decisions](#decisions) lists. All steps of the [order of work](#order-of-work) exist in code.

[Layers](layers.md) · [Async calls](async-calls.md) · [Retries and errors](errors.md) · [Native types](native-types.md) · [Application schema](application-schema.md) · [The API of today](../../bindings/js/typescript.md)

The package stays `bigip-control`, with one native module and one set of classes for JavaScript and TypeScript. The change is in what the compiler knows. Today the types describe the shape of each value. In this design they also say which step comes next: test `ready` before a commit, give a request ID before a change of a device, and look at `kind` before a retry.

## Locate the binding boundary

The TypeScript checker constrains which method can follow a local draft
operation. The execution layer admits work and records the result. A typed
value at compile time does not establish a native capability on a device.

<a id="typescript-layer-diagram"></a>

<!-- diagram: linked control-layers -->

![The binding supplies the caller interface. The adaptor projects observations. Checked execution records admitted work.](../guides/control-layers.svg)

[Detailed layer boundaries](layers.md#layers) ·
[Shared rules for time limits and cancellation](async-calls.md#rules-for-every-language) ·
[TypeScript binding reference](../../bindings/js/typescript.md)

## What the API of today does

These results are from control `ead95b3b`, with a debug build of the native module on Linux x64, Node.js 22.24 and the fixture device. The compilers are TypeScript 5.9.3, 6.0.3 and 7.1.2, in strict mode.

| Test | Result | Answer in this design |
|---|---|---|
| Look for onboarding and native workloads | Node.js has neither. The C ABI has both. | [`device.baseline` and `device.workloads`](#two-boundaries) |
| `adaptor.run("change-1")` with the request ID of the program | `bigip.run.not-found`. A run has a different ID. C and Python have a lookup by request ID, and Node.js does not. | [`draft.findRun` and `adaptor.runForRequest`](#request-ids-and-recovery) |
| A new process makes the same draft with the same request ID after a commit | `bigip.request.reused`, a `ConflictError`, because the preview has a new baseline. The same transaction object does find its run. | The lookup comes before the draft is sent |
| `device.transaction(settings)`, where `settings` has `requestID` | Accepted. The library makes a random ID, so the program cannot find the run. | [Checks at run time](#checks-at-run-time) |
| `error.class` after a lost commit reply | `"unavailable"`, on an `InDoubtError`. A `switch` on `class` can thus send a change again. | [Test `kind` first](#errors) |
| `if (error.class === "stale")` | Does not narrow, because the type also permits every other string | Closed unions |
| `RestDriver.route(…).get()` with a failure | A `BindingError`, and `isBigipError` gives false. The same failure in `device.load` is an `UnavailableError`. | One family of errors |
| `preview()` before `load` | `ready` is false, and `blockers` and `requirements` are both empty, so the program gets no reason. The core knows the reads that it needs. The JSON of `bigip_preview_json` leaves them out, although `control.h` promises them. | Corrected in the core: the JSON has `requirements` |
| A `number` above 2⁵³ − 1 as a field value | Refused, with a plain `RangeError` | Refused, with an `InvalidRangeError` |
| `if (outcome.committed)`, then `outcome.attempt` | Still `string \| null` | [Unions](#narrowing) |
| `device.load({})` | Compiles, and fails at run time | A union of `kind` and `keys` |
| `device.load({ kind, signal })` where `signal` can be undefined | Does not compile with `exactOptionalPropertyTypes` | Each option also accepts `undefined` |
| `set` on the draft of a declaration | Accepted | [`Draft` and `Transaction`](#drafts) |

## Two boundaries

Onboarding changes a device. A workload changes an application on it. Different people approve them, and they fail in different ways, so each has its own object on the device and its own subpath for types.

| Subpath | On the device | Has |
|---|---|---|
| `bigip-control/baseline` | `device.baseline` | Readiness, licence, first login, provisioning, DNS and NTP, Declarative Onboarding, packages, software |
| `bigip-control/workload` | `device.workloads` | Native documents and their status, the Declarative API, iApps, iApps LX |

- **Why an object and not 25 methods.** A TypeScript programmer finds an API by typing a dot. `device.` then shows a short list, and `device.baseline.` shows only onboarding. Python and Go have all these methods on the device.
- **Why no classes to construct.** Both objects do no I/O and come from a device, as `device.transaction()` does. A program imports from the subpaths only to name a type.
- **Names.** A method of the baseline is a verb, such as `provision` or `installPackage`. `onboard` is Declarative Onboarding, and `baseline` is the whole boundary, as in Rust.

### Onboarding, from start to end

```ts
import {
  Adaptor, Connection, TmshDriver, type Draft, type Outcome, type Readiness, type ReadyPreview,
} from "bigip-control";

function report(readiness: Readiness): string {
  if (readiness.configurationReady) return `ready, phase ${readiness.mcpPhase}`;       // the type is "running" here
  if (readiness.config === null) return "the device gave no configuration flag";      // null is not false
  return `not ready, phase ${readiness.mcpPhase ?? "unknown"}`;
}

/** Commits a draft one time. A new process that calls it again finds the first run. */
export async function once(
  draft: Draft, approve: (preview: ReadyPreview) => Promise<boolean>, signal: AbortSignal,
): Promise<Outcome> {
  const earlier = await draft.findRun({ signal });          // refuses an ID that another change used
  if (earlier) return earlier.outcome({ signal });          // rejects if that run did not commit

  await draft.load({ signal });
  const preview = draft.preview();
  if (!preview.ready) throw new AggregateError(preview.blockers, `blocked, still needs ${preview.requirements.join()}`);
  if (!await approve(preview)) throw new Error(`${draft.requestId} is not approved`);
  if (preview.irreversible.length > 0) draft.acceptIrreversible();
  return draft.commit({ signal });
}

export async function onboard(
  host: string, change: string, password: () => Promise<string>,
  approve: (preview: ReadyPreview) => Promise<boolean>, signal: AbortSignal,
): Promise<void> {
  const settings = { journal: "/var/lib/bigip", credentials: password, signal };
  const ssh = Connection.ssh(host, "admin", "/etc/bigip/known_hosts");     // REST can stop during a module change
  await using adaptor = await Adaptor.open({ "east-a": new TmshDriver(ssh) }, settings);
  const { baseline } = adaptor.device("east-a");

  const readiness = await baseline.readiness({ signal });
  console.log(report(readiness));
  if (!readiness.configurationReady) return;

  await using dns = baseline.setNetwork({ requestId: `${change}-dns`, service: "dns", nameServers: ["192.0.2.53"] });
  await once(dns, approve, signal);
  await using waf = baseline.provision({ requestId: `${change}-asm`, module: "asm", level: "nominal" });
  await once(waf, approve, signal);
}
```

What the compiler does here:

- After `if (readiness.configurationReady)`, `mcpPhase` has the type `"running"`. Before it, each flag can be `null`, which means that the device gave no evidence. The program must handle that case, because `null` is not `boolean`.
- `preview.blockers` is an empty tuple after the test of `ready`. A preview that is not ready can have no blockers: before `load`, it has only requirements, the objects to read first. Thus the type does not promise a blocker.
- The example uses SSH, because the core sends DNS and provisioning changes through tmsh.
- `approve` takes a `ReadyPreview`, so nobody can approve a blocked change by mistake.

### A workload, from start to end

```ts
import { type Adaptor, InDoubtError, defineWorkload, isBigipError } from "bigip-control";
import { Pool } from "bigip-control/model/ltm";

export const checkout = defineWorkload({
  version: 1,
  application: "checkout",
  owner: "payments",
  components: {
    listener: { kind: "ltm/virtual", role: "edge", name: "/P/listener", uses: { "default-pool": "service" } },
    service: { kind: "ltm/pool", role: "edge", name: "/P/backend", spec: { "load-balancing-mode": "ratio-member" } },
    probe: { kind: "ltm/monitor/http", name: "/Common/http", management: "borrowed" },
  },
});

export async function deploy(adaptor: Adaptor, requestId: string, signal: AbortSignal): Promise<string> {
  const device = adaptor.device("east-a");
  const placement = { edge: "east-a" };                 // `edge` comes from the document
  await using draft = device.workloads.native(checkout, { placement, requestId });
  try {
    const earlier = await draft.findRun({ signal });
    if (!earlier) {
      await draft.load({ signal });
      const preview = draft.preview();
      if (!preview.ready) return `blocked: ${preview.blockers.map(blocker => blocker.code).join()}`;
    }
    const outcome = await (earlier ? earlier.outcome({ signal }) : draft.commit({ signal }));
    if (outcome.state === "satisfied") return "the device has this";
    console.log(`attempt ${outcome.attempt} of ${outcome.run.id}`);
  } catch (error) {
    if (signal.aborted && draft.run) return `still running: ${draft.run.id}`;   // the wait ended, not the run
    if (error instanceof InDoubtError) return `ask later: ${error.run.id}`;     // never send again
    if (isBigipError(error) && error.kind === "error" && error.class === "refused") return `refused at ${error.step}`;
    throw error;
  }
  const waiting = (await device.workloads.status(checkout, { placement, signal }))
    .flatMap(status => status.state === "unknown" ? [`${status.key.name}: ${status.noStatus}`] : []);
  const view = await device.load({ keys: [Pool.keyOf(device, "/P/backend")], signal });
  const ratios = [...view.get(Pool, "/P/backend")?.members.values() ?? []].map(member => member.ratio ?? 1);
  return `total ratio ${ratios.reduce((sum, ratio) => sum + ratio, 0)}, no state for ${waiting.join() || "none"}`;
}
```

- **`defineWorkload` gives the document its types and does nothing else.** It returns its argument. It is a function because TypeScript infers literal names from an argument, and a type annotation would lose them. Tools such as Vite use the same pattern in `defineConfig`.
- The compiler then knows that the document has the role `edge`, and refuses a placement that leaves it out. It also refuses a `uses` entry that names no component.
- The names in the document stay as they are, such as `for_each` and `load-balancing-mode`. The object is the same document as the YAML, and the core checks it. A second spelling in camelCase would need a translation and a second manual.
- The types of `spec`, `uses`, `bridges` and each entry come from the same rules as the compiler in the core. A link takes only a component of a kind that the field can name.
- YAML or JSON text is also accepted. Then a placement can have any role, and the core checks it.
- The compiler does not check the fields in `spec`. The core refuses an unknown field in the preview. Types for `spec` can come later from the catalogue.

## Drafts

`Draft` has the steps that every change has: `load`, `preview`, `check`, `qualify`, `prepare`, `submit`, `commit`, `stored`, the accepts and `close`. `Transaction` extends it with the edits: `set`, `clear`, `add`, `delete`, `converge` and `secret`.

`device.transaction()` gives a `Transaction`. Each method of the two boundaries gives a `Draft`, so an object edit in an onboarding document does not compile. `device.restore` also gives a `Draft`, because the stored form does not say which kind it was.

The accepts stay methods with the same names as in the other languages. A reviewer can search for `acceptIrreversible` in any of them.

## Request IDs and recovery

`requestId` is **required** in both boundaries, and stays optional in `device.transaction()`. The other languages make it optional everywhere. A provisioning change can restart services, and the web server can stay down after it, so a lost reply is a normal event there. A program can recover from it only with an ID that it kept.

`draft.findRun()` gives the `Run` that an earlier process made for the same change, or `null` if the journal has none. It reads only the journal, so it comes before `load`. It gives `null` and no error, because "not yet" is the usual answer at the first start.

**It compares the change and not only the ID.** If the run has another device, owner or edits, `findRun` rejects with a `ConflictError` and the code `bigip.request.reused`. Thus a program never gets the outcome of another document.

- The core can do this without a baseline. The journal keeps the owner, the claims and the edits of a run, and `load` changes none of them. It adds only the evidence for a secret, and `intent_digest` in `crates/execution` already ignores that.
- The run of a workload keeps this digest as `typed_intent`. For a draft without one, the core makes the digest from the edits of the run. I tested both forms on a file journal with a draft that was not loaded: the same change matched, and a changed one did not.
- The comparison belongs in the core, as `Transaction::find_run`, with one C function. Each binding can then have it.
- A later version of the library could write the same edit in another form. The comparison then refuses. That is the safe result, and `runForRequest` still finds the run.

`adaptor.runForRequest(id)` stays for a program that has only the ID, such as a tool for an operator. It compares nothing, and its documentation says so.

| Event | What the program sees | What it does |
|---|---|---|
| Abort before admission | `signal.reason`, and `draft.run` is `null` | Nothing was sent. Commit again. |
| Abort after admission | `signal.reason`, and `draft.run` is a `Run` | `draft.run.outcome()` |
| Lost reply | `InDoubtError` with `run.id` | `run.outcome()` later. Never commit again. |
| The process ended | Nothing | The same draft again, `findRun()`, then `outcome()` |
| The ID was used for another change | `ConflictError` with `bigip.request.reused` | Correct the program, or use a new ID |
| The earlier run ended and did not commit | `outcome()` rejects with the error of that run, such as `RefusedError` or `StaleError` | Correct the cause, then use a **new ID** |

I tested the row for a process that ended with the current module, a lost commit reply and a new adaptor on the same journal. The run went from `in-doubt` to `committed`, and the device had one commit.

**An outcome is never a failure.** Its `state` is `committed` or `satisfied`. With `satisfied`, the device has the values, but nothing shows that this run made them, so `committed` is false and there is no revert. In the lab, each declaration of the Declarative API ended so after a crash. The name `committed` stays as in the other bindings.

**A run can stay in doubt.** In the lab, a crash in the create of an iApp service or an iApps LX block had this result, because the device does not show who made it. The run is device-wide, so it stops each later change of that device through the same journal with `bigip.lock.held`. A person ends it with `run.review()` and then `run.close(review, { actor, reason })`: the close reads the device again, and refuses if it shows something else than the review. The state stays `in-doubt`, and nothing is sent. The [execution contracts](execution-contracts.md) have the rules.

**A run that ended stays ended.** `once` with the ID of a run that did not commit rejects with the same error each time, and sends nothing. This is correct: the ID names one approved change, and its answer does not change. A new try is a new decision, so it needs a new ID. A draft that was never submitted has no run, so its ID is still free: for example, after a blocked preview or a refused approval.

**Why a run ended.** `(await run.status()).cause` is the error of a run that did not commit or is in doubt, or null. It has the form of WB-094, as in every binding.

## Narrowing

One rule decides each type. A set that the library makes is a **closed union**, and the words of a device are an **open string**.

- Closed: the state of a run, `delivery`, `class`, `kind`, the advice for a retry, the classification of a change, and the state of an object. The native module and the types are in one package, so they cannot disagree. A `switch` can then be complete, and `satisfies never` proves it.
- Open: the MCP phase, the availability of an object, and messages.
- Between them: `Word<"yes" | "no">` for a field with keywords in the catalogue. The editor offers the words, and the compiler accepts others, because the catalogue lists words that a field *also* accepts and not all of its values. An edit is limited to the words only where the catalogue has the full set of them.

The edit of a change is also closed: `set`, `clear`, `add`, `delete` or `secret`. A pending value is a `set` with the classification `pending`.

`Preview`, `Outcome`, `Readiness` and `ObjectStatus` become unions with one field that tells the cases apart. `Preview` and `Outcome` are then types and not classes. No program can construct them today, so the only loss is `instanceof Preview`.

## Keys and typed objects

`Key` gets its kind as a type: `Key<"ltm/pool">`. TypeScript infers it from the argument of `device.key("ltm/pool", path)`, so the program writes nothing more.

```ts
const pool = Pool.keyOf(device, "/P/backend");           // Key<"ltm/pool">
new PoolEdit(tx, pool).set({ serviceDownAction: "reselect" });
new VirtualEdit(tx, virtual).set({ defaultPool: pool }); // a key of a virtual server does not compile
PoolEdit.add(tx, Pool.keyOf(device, "/P/new"), { serviceDownAction: "reselect" });
const found = view.get(Pool, "/P/backend");             // Pool | undefined
```

- The class is the one place that joins the kind at run time to its type. Thus no table of all kinds is necessary, and a program loads only the module that it imports.
- **A view has the same calls as in Python, Java and Kotlin.** `view.get(Pool, path)` gives a typed object, `view.all(Pool)` gives each object of a class, and `view.observation(key)` gives what the source said, without types. JavaScript cannot find a class from a key, so `get` always takes the class. `undefined` means that the device does not have the object, and an object that the load did not read is a `NotLoadedError`.
- `PoolFields`, `PoolEdit` and the type of each link come from the generator, and use the keywords and the link targets that the catalogue has.
- **A link is the object that it leads to.** `server.defaultPool` is a `Pool`, and `entry.cert` is a `FileSslCert`, so an editor completes the path from a virtual server to a certificate. The core follows the link in the view, and the call does no I/O. `usedBy` goes back.
- **`null` means that the device has no value.** A value that a source cannot give, and a target that the load did not read, are errors with the name of the object, the field and the source.
- **An edit takes an object with `set`, and names with `clear`.** The first version had a setter for each field and a method such as `clearDescription`. An object is the form that a JavaScript program expects for a set of changes, the compiler finds a misspelt name in it, and an assignment to an object that holds only changes looked like a read object.
- **The tables are data.** Each module of the model has one table of fields, and `_kinds.mts` builds the classes from it at import, in about 20 ms for `ltm`. The declarations are generated separately, so the types cost nothing at run time.
- The untyped form with paths stays, for kinds and fields that a program learns at run time.

## Checks at run time

Types disappear at run time, and JavaScript has none, so each public method checks what it gets.

- **An unknown option is an error**, `InvalidError` with the code `bigip.call.option`. The compiler finds a misspelt name only in an object literal at the call. Settings from a file or a variable pass it.
- **Native calls are not validated twice.** The module of the same package makes the values, so a schema library would only add a dependency. The package has no run-time dependencies.
- **Data from outside goes to the core.** A document, a stored preview and an archive are checked by the same Rust code as in each other language. A cast in TypeScript cannot skip it.
- **Errors in an argument are errors of the library too.** They extend `TypeError` or `RangeError`, and `isBigipError` is true for them.

## Promises and cancellation

The [rules](async-calls.md#javascript-and-typescript) are decided and stay: each I/O call gives a `Promise` and takes `{ signal }`, an abort rejects with `signal.reason`, and it ends the wait and not the run. A limit is `AbortSignal.timeout(30_000)`, and `AbortSignal.any` joins it to another signal. These are parts of the platform, as in `fetch`, so the library has no timeout option of its own.

For a Go programmer, an `AbortSignal` is a `context.Context` without the values, and `signal.reason` is `context.Cause`.

The sync entry stays, with `{ timeout }` in milliseconds, and gets both boundaries, `findRun` and `runForRequest`.

## Lifetime

`await using` closes an adaptor, a draft or a prepared transaction at the end of its block, also after an error. It is `defer` with a type. The close of a draft discards it, and never fails, so it cannot hide the first error. `close()` stays for a program that keeps a handle longer.

## Errors

The classes and their names stay. Three things change:

1. **One family.** `BindingError` goes. A raw call of a driver rejects with the same classes as the adaptor. `TmshError` and `SecretError` go too: `delivery` tells how far a change came, and the code has the reason of a secret, such as `bigip.secret.not-found`. An argument that the package itself refuses is an `InvalidError`, and `retryAfterMs` is in milliseconds. A raw change whose error does not say how far it came is `maybe-delivered`.
2. **`AnyBigipError`** is the union of all classes, and `isBigipError` narrows `unknown` to it. Each class has its own literal for `kind` and `class`.
3. **`kind` comes first.** An error in doubt keeps the `class` of its last try. In the union, `class === "unavailable"` therefore also matches `InDoubtError`, and the compiler says so. After `kind === "error"`, the class selects one type.

```ts
switch (error.kind) {
  case "in-doubt": return `ask ${error.run.id}`;
  case "partial": return `${error.outcomes.length} items`;
  case "lost-race": return `lost to ${error.winner}`;
  case "error": break;
  default: return error satisfies never;      // a new kind stops the build here
}
```

A class that the package does not know gives `UnknownBigipError` with the class `"unknown"`, which is the word that the core has for it. It is never retryable. The sentence in [errors](errors.md#typescript-and-javascript) that `class` narrows today must change with the code.

## Exact values

- An integer of a typed class is a `number`, because a ratio or a time limit is a number to each JavaScript program. A value above 2⁵³ − 1 is an `InvalidRangeError`, and the field by its name still gives it. No digit is lost without a message.
- A counter, a revision and an integer of a field by its name are a `bigint`. TypeScript refuses `count + 1` and accepts `count + 1n`.
- A program can set an integer with a safe `number` or a `bigint`.
- `JSON.stringify` refuses a `bigint`. `JSON.stringify(value, (_, v) => typeof v === "bigint" ? String(v) : v)` writes all the digits as text. The manual gives this line, and the library adds no serialiser. `JSON.rawJSON` can write them as a JSON number, but only TypeScript 7 with the library `ES2026` has its type.
- The profiler has two forms of the same counters: decimal strings in snake_case from `invoke`, and `bigint` in camelCase from the classes. `invoke` and its types move to `bigip-control/protocol`, so the main entry has only the second form.
- A time limit that a program gives is in milliseconds, as in all of Node.js. `setHoldLimit(seconds)` becomes `setHoldLimitMs`, and `limitSeconds` of the tmsh writer becomes `limitMs`.
- A time of the program, the journal or a statistic is a `Date`: `claim.at`, `sample.time` and the `at` of a failed try.
- `Temporal` is not in this version. Node.js 26 has it, and 24 does not. Durations from a device stay a `bigint` with the unit in the documentation.

## Package

```json
{
  "name": "bigip-control",
  "type": "module",
  "engines": { "node": "^22.12.0 || ^24.0.0 || >=26.15.1" },
  "exports": {
    ".": { "types": "./dist/index.d.mts", "default": "./dist/index.mjs" },
    "./baseline": { "types": "./dist/baseline/index.d.mts", "default": "./dist/baseline/index.mjs" },
    "./workload": { "types": "./dist/workload/index.d.mts", "default": "./dist/workload/index.mjs" }
  },
  "files": ["dist", "native/*/bigip.node"],
  "peerDependencies": { "@types/node": ">=22" },
  "peerDependenciesMeta": { "@types/node": { "optional": true } }
}
```

The other subpaths of today stay. `private: true` stays until James asks for a publication.

- **Source in TypeScript.** The source is `.mts`, and `npm run build` writes the `.mjs` and `.d.mts` files of `dist`. The tests and the examples import `bigip-control` by name, so they use the same files as a program. The generated model stays as it is, because its declarations come from the catalogue. `tools/node_binding.py` builds the native module and `dist`.
- **Each entry works alone.** A program that imports only `bigip-control/estate` gets the native module too. A test calls each entry in its own process, with `import` and with `require()`.
- **Two sets of classes.** The classes of `bigip-control/sync` have their own declarations, so an async call cannot come into a synchronous program. Both sets share one implementation.
- **One reference.** TypeDoc reads the source and makes one API reference for JavaScript and TypeScript.
- **Not in this version:** npm packages with a native module for each platform. A bundle has the module of its own platform.
- **ES modules only.** `require("bigip-control")` also works in current Node.js, because the package has no top-level `await`. A test keeps it so. A second CommonJS build would load two copies of each class.
- **Node.js types.** The declarations use `AbortSignal`, `Response` and `URL`. Without `@types/node` or the DOM library, ten errors come from inside the package. An optional peer dependency states this.
- **Compilers.** The package builds with TypeScript 7.1. The consumer tests also use 6.0 and 5.9. TypeDoc 0.28 accepts only up to 6.0, so the manual builds with 6.0.
- **The browser** package does not change in this chunk. It has no device, so it has neither boundary.

## Verification

`tools/package-bindings.py` packs the module. Each consumer project installs the archive with `npm install`, and nothing else from the repository.

| Check | How |
|---|---|
| Imports by package name | Each subpath, with `module` as `NodeNext` and as `Preserve` for a bundler |
| Strict compilation | TypeScript 5.9.3, 6.0.3 and 7.1.2, with `strict`, `exactOptionalPropertyTypes`, `noUncheckedIndexedAccess` and `skipLibCheck` off |
| Invalid options | `@ts-expect-error` for the compiler, and the same calls at run time for `bigip.call.option` |
| Narrowing | Readiness, preview, outcome, status and errors, with a complete `switch` for each closed union |
| Counters above 2⁵³ | Read, add, write as JSON and compare the digits |
| Recovery in both boundaries | Abort after admission, and a lost commit reply. Then a new process makes the same draft and calls `findRun`. The fixture counts its writes and commits, and the resolver counts its calls: one commit, and no new call for a secret. The same ID with another owner, document or device is refused. A run that was refused gives its error again. |
| Lifetime | An error in an `await using` block, and a Worker that ends during a wait |
| Node.js | 22, 24 and 26 |

The onboarding writes need the private capability overlay in [fixtures](../../fixtures/overlays/onboarding.toml), so a test of that write in Node.js needs a native module that is built with it. The tests of step 3 cover the draft of `onboard` and not its write. `crates/control/tests/onboarding.rs` covers the write.

The types of this design exist as a sketch with no code behind them. Both examples and 16 lines that must fail give the expected result with the three compilers, with the options in the table. The sketch is not in the repository.

## Order of work

The requirements in the C JSON come first, before the final release candidate of the rearchitecture. Every other step lands after that candidate, one at a time and each with its tests.

1. `findRun` in the core and in C, `runForRequest`, the reason why a run ended, closed unions, the unions of preview and outcome, `kind` and `class`, and refusal of unknown options. This closes the cases that can send a change again. **Done.**
2. `Draft` and `device.workloads`. **Done.**
3. `device.baseline`. **Done.** Two things differ from the first sketch:
   - `sha256` is required for the install and the upgrade of a package. The core accepts a draft without it and refuses the run, so the type finds the error earlier.
   - `baseline.software()` reads the images and the boot volumes, because `installSoftware` needs a volume that is not active.
4. One family of errors for the raw calls, `bigip-control/protocol`, and the limits in milliseconds. **Done.**
5. `Key<K>`, `find`, the links, and the fields and keywords from the generator. **Done.**
6. The source in TypeScript, one layer at a time, and the package. **Done, before step 5.**
7. The manual for both languages, the comments in the examples, and the review of the packed module by a program outside the repository. **Done.**

Steps 2 and 3 add functions to `bindings/js/native` for calls that `bindings/c/bigip/control.h` already has. The readiness of one service, such as REST after a module change, is only in Rust today. It needs a C function first, so it is not in this design.

## Decisions

The steward decided these on 2026-12-24.

1. **Each supported line of Node.js works, from the oldest LTS to Current.** James decided this on 2026-12-24. On that day the lines are 22, 24 and 26, and 26 is the newest until 27 comes in April 2027. Version 22 ends in April 2027, and it cannot run `await using` without a compiler, so the tests and the examples for it close in a `finally`. The binding refuses 26 before 26.15.1, because `JSON.parse` has CVE-2026-143945 there. On 22 it needs 22.12, the first version where `require()` of an ES module works without a flag.
2. **Breaking changes have no aliases.** `BindingError`, `TmshError`, `SecretError`, `Providers`, `device.declaredWorkload`, `invoke` in the main entry and the names with seconds go. The journal, the resolver and the credentials function are options of `Adaptor.open`, because a Node.js program expects an object of options.
3. **The estate coordinator** is a separate item after this chunk. C, Go and Python can run a stage over more than one device, and Node.js can only preview.
4. **`requestId` is required** in both boundaries, and stays optional in the other languages.
5. **`bindings/generator/src/js.rs` and [errors](errors.md)** can change after batch 30 is on `main`.

The review also changed the design: `findRun` compares the change, `Run` gets the reason of WB-094, and a run that did not commit needs a new ID for a new try.
