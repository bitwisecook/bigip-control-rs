# Retries and errors

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Layers](layers.md) · [Public API](api/README.md) · [Shared catalogue](shared-catalogue.md) · [Execution contracts](execution-contracts.md)

A program sees a network failure only when the library cannot hide it safely. The library tries again where a second try cannot do harm, and it stops where a second try could apply a change two times. When it stops, the program gets one error, in the native form of its language, with the same structured facts in every language.

[Checked execution boundaries](execution-timelines.md) · [Caller waits and cancellation](async-calls.md#run-admission-and-caller-waits) · [Glossary](../glossary.rst)

## Error handling by language

Open the manual for the language and runtime that your program uses. These pages show how to read an error, inspect the original run or recover where the binding supports it.

| Runtime | Manual |
| --- | --- |
| Rust | [Errors and recovery](../../crates/control/docs/errors-and-recovery.md) |
| Python | [Errors and recovery](../../bindings/python/docs/errors.md) |
| Go | [Errors and recovery](../../bindings/go/docs/errors-and-recovery.md) |
| C and C++ | [C errors and recovery](../../bindings/c/docs/errors-and-recovery.md) · [C++ errors and recovery](../../bindings/cpp/docs/errors-and-recovery.md) |
| Tcl and Ruby | [Tcl errors and recovery](../../bindings/tcl/docs/errors.md) · [Ruby errors and recovery](../../bindings/ruby/docs/checked-execution.md) |
| Java and Kotlin | [Java errors and recovery](../../bindings/java/docs/errors.md) · [Kotlin errors and recovery](../../bindings/kotlin/docs/errors-and-recovery.md) |
| JavaScript and TypeScript in Node.js | [JavaScript recovery](../../bindings/js/docs/javascript/checked-execution.md) · [TypeScript error narrowing](../../bindings/js/docs/typescript/checked-execution.md) |
| WebAssembly in a browser | [Inspect and recover a browser fixture](../../bindings/wasm/docs/checked-execution.md) |
| Swift | [Errors and recovery](../../bindings/swift/docs/errors-and-recovery.md) |

## Use delivery evidence to choose the next action

The driver records the native reply or transport [delivery](../glossary.rst#term-Delivery) evidence. The executor records an attempt when it admits work. If the driver might have sent a change, reopen the same run and use its recorded evidence to find the outcome.

<a id="errors-flow-diagram"></a>

<!-- diagram: linked execution-flow -->

![The host submits a request ID. The journal stores the admitted run. The worker sends a scoped attempt and verifies its effect.](../guides/execution-flow.svg)

[Inspect Python errors](../../bindings/python/docs/adaptor.md#errors) · [Recover an admitted Python run](async-calls.md#recovering-an-admitted-run) · [Diagram source](../guides/execution-flow.dot)

<a id="errors-worked-example"></a>

In a checkout with the Python binding installed, run the fixture below. It opens the same admitted run through the blocking and asynchronous facades. Both report `committed`.

```bash
python bindings/python/examples/adaptor/durable_run.py
```

## Retries

### Which layer tries again

One layer owns each kind of second try. Two layers never try the same exchange again, so a failure cannot cause attempts multiplied by attempts.

| Layer | Tries again | Never |
|---|---|---|
| Transport | Opens the connection again, does the TLS or SSH handshake again, and reports the delivery of each exchange: `NotSent`, `MaybeDelivered` or `Answered` | Sends an exchange again |
| Driver | Sends a read again, and an exchange that the transport reports `NotSent`. Logs in again after an expired token, then continues. Reports the delivery of every other exchange as it is. | Sends anything again after `MaybeDelivered`. Decides by a retry class. |
| Adaptor | Decides after `MaybeDelivered`, by the retry class of each step: a stage by digest again, a REST step again after a read of the queue, a create to a readback. Follows an apply by its receipt. Reads again after a change of revision. | Sends a `once` step again. Switches again without `resolve`. Starts an apply again. |
| Execution | Starts a new attempt after proof, as the [execution contract](execution-contracts.md#leases-claims-and-fences) says. Takes a lock again with a new token, after `resolve`. | Starts an attempt while one is in doubt, except with the same device fence |

An HTTP status alone does not prove that a change had no effect. A queued REST transaction that was not committed continues only when the driver finds it by its ID, or after proof that the device discarded it. A new login and a new connection change only the session, never the state of an attempt.

### Retry classes

The catalogue gives each step a retry class. The driver acts only on `NotSent` and on a read. After `MaybeDelivered`, the adaptor acts on the class.

| Class | Examples | After `NotSent` | After `MaybeDelivered` |
|---|---|---|---|
| `read` | GET, `list`, `show`, tmctl, tmstat, a file download | Again | Again |
| `idempotent` | A stage by digest, an upload with a digest | Again | Again, then a readback. The digest or the fence makes a second delivery equal to the first. |
| `replace` | A PUT or PATCH of a full value without a fence | Again | Never as a replay: a late delivery of the first request could write over a later change of another writer. The driver returns `InDoubt`. A new attempt needs proof that the first had no effect and cannot commit late, or a qualified deduplication of the path. |
| `create` | POST of a new object, `create`, the first step of a lock | Again | Again. "Already exists" then goes to a readback. Equal to the request is not proof that this attempt made it, so it gives no ownership and no inverse delete. The attempt is `Committed` only with a fence record or a receipt that names it. Different is a conflict. |
| `once` | A commit, a tmsh `submit`, an apply, an access `generation-action increment`, a task start, a save, a capture | Again | Never. The adaptor gives `InDoubt` with the receipt. A lost reply can leave no receipt, such as the ID of a task. Then the adaptor finds the task, through the driver, by a mark of the attempt in it, where the path has one, and otherwise keeps the attempt unresolved. |
| `session` | The lines of a tmsh transaction before `submit`, and the steps of a REST transaction before its commit | The full session again, on a new connection. For REST, the step again. | tmsh: the full session again, if `submit` was not sent, else `once`. REST: the adaptor reads the queue of the transaction through the driver, and adds the step again only if it is not there. A step that it cannot find is in doubt, and the transaction is abandoned before its commit. |

### What starts a second try

The adaptor classifies a failure by the transport event, the HTTP status, and the message ID of the device, which the driver gives as they are, such as the eight hexadecimal digits before the severity in a tmsh or REST message. The catalogue gives each known message ID a code and a class. No layer reads the text of a message.

| Event | Class | Second try |
|---|---|---|
| Connection refused, reset or closed; TLS or SSH failure; no reply before the exchange limit | `unavailable` | By the retry class and the delivery |
| A TLS certificate or an SSH host key that is not trusted | `integrity` | No second try. The request was not sent. |
| HTTP 502, 503 or 504; the REST service restarts; the configuration database is not in the running phase | `unavailable` | By the retry class. The driver waits for the running phase. |
| HTTP 400 or 500 without a reason: a message with only the sender and the method, a page of the web server, or no message | `unavailable` | By the retry class. The REST service stops waiting for a write after about 60 seconds, and the write goes on, so the delivery of a write is `maybe-delivered`. A read that waits for that write can get the same reply. |
| HTTP 401 with an expired token | `unauthenticated` | One login, then again as `NotSent`, because the device did not act on the request |
| HTTP 429, a limit of tokens or sessions, a task already in progress | `exhausted` | After the delay that the device gives, or a backoff |
| Every other class | Not transient | No second try |

A REST transaction that the device no longer knows is a special case: "not found" after a commit is not proof that nothing changed. The driver gives the reply as it is. The adaptor gives `InDoubt` and reads the fence.

An HTTP 500 in reply to a commit is the same: the adaptor gives `InDoubt`, and the state of the transaction, the fence or the mark of the WAF task settles it. A declaration and a merge have no fence, so a readback settles them. A 500 from the Declarative API with `write: broken pipe` means that its service lost the connection to mcpd: the message of the run in doubt says so, and that `declared` may need a restart. The library does not restart it. For a read, and for a step before the commit, a 500 is an answer.

A tmsh or shell exchange that ends without an exit status is a lost reply, also when all its output arrived. For a change, the delivery is `MaybeDelivered`. For a read, the output is not complete, so it never shows that an object is absent. A carrier that a program supplies follows the same rule: a reply with no exit status is never a success. tmsh gives exit status 0 for each input, so a merge with status 0 commits only when the readback shows its content. An object that is absent or has other content gives `InDoubt`.

BIG-IP also gives "not found" for an object in a partition that the account cannot see. For each such reply outside `/Common`, the adaptor reads the folder of the partition. If the account does not see the folder, the presence is unknown and not absent. A preview then refuses each edit of the object and of its parts with `bigip.preview.incomplete-baseline`, and a delete whose reply was lost stays `InDoubt`. A partition that does not exist gives the same result.

### Runs of an older journal

Before this rule, a cut SSH connection could give a run the state `committed` when the device changed nothing. The state is final, so a recovery does not correct it. A run can be affected when all of these are true:

- Its state is `committed`, and an attempt has a unit with the route `route:tmsh-transaction:1` or `route:tmsh-merge:1`.
- The unit went over SSH, with a bash or a tmsh login. REST and the shell over REST always give a status.
- An older version drove the run. The journal does not record the version or the missing change.

To check such a run, read the device, and do not send the change again before that:

1. Read the data group, or the record of the shared data group, that `fence` of the unit names. If it names an attempt of the run, the change committed.
2. If there is no fence and `released` is false, the change did not commit.
3. If `released` is true, a recovery possibly removed the fence, so its absence proves nothing. A merge never has a fence. In both cases, compare the object with the edits of the run. The object can also show a later change of another writer.

### Pool members that an older build changed over REST

Up to main `449e3626`, a change of a pool member over REST sent the whole member list
(`route:ltm-pool-replace:1`). BIG-IP then set the description, the priority group, the
connection limit and the own monitor of every member in the pool back to the default.
The run says `committed`, and its inverse does not bring these values back.

- **To find such a run:** look in its stored preview for a step with a `members` list
  in `units[].steps[].rest.body`.
- **To repair the pool:** compare its members with an archive from before the run. The
  journal does not have the lost values.
- A build after that revision does not send a stored unit with this route.

### Limits

- **The call budget.** Each `Call` carries a deadline and a cancellation. A second try never goes past the deadline. The driver gives the remaining budget to each exchange.
- **The policy.** A `RetryPolicy` sets the maximum attempts, the first delay, the factor, the maximum delay and the jitter. It also sets the classes that the driver can try again: by default, all except `once` and `replace`. A caller can make the policy stricter, never looser than the class.
- **A limit of requests.** After a 429, a read waits as long as `Retry-After` says, or 1 s, 2 s, 4 s and then 8 s. It ends after 30 s of such waits, or at the deadline, and gives the 429. `RetryPolicy::limit_wait` sets the 30 s. These tries are not in the maximum attempts. A write never goes again after a 429, because no test shows that BIG-IP never acts on such a request.
- **The device.** The [rate limiter](api/operations.md) gives one budget for each device, tenant and site. After a number of failures in sequence, the driver marks the session `unavailable` for a time, and calls fail at once with that problem.
- **Reconnection.** The transport opens a new connection and the driver logs in with the same account, so a REST transaction stays reachable. A tmsh session loses its folder and its open transaction. The driver sends its first lines again, such as `cd`, and starts the transaction again only if `submit` was not sent.
- **A new incarnation.** When the device restarted, its revision incarnation changes. The adaptor reads the views again before a write.
- **Evidence.** Each second try is an event of the attempt in the trace, with its cause and delivery. The `bigip.attempts` metric counts them.

## Errors

### One taxonomy

Every layer has its own Rust error type, and each converts to one public error. The class of the error decides its native type in each language. A program handles a class, not a code. A code gives detail for logs, tests and support.

| Type | Class | Meaning | What the program does |
|---|---|---|---|
| `InvalidError` | `invalid` | The request is not correct: a field, a value, a path, a plan | Fix the input |
| `UnsupportedError` | `unsupported` | The build, the driver, the carrier or the module cannot do this. A role that does not permit it is `denied`. | Use another profile, or do not do it |
| `MissingInputError` | `missing-input` | A secret, a file or a value is not available | Supply it |
| `UnauthenticatedError` | `unauthenticated` | The device refused the credentials, also after one new login | Fix the credentials |
| `DeniedError` | `denied` | The role or the partition does not permit the operation | Use another account |
| `NotFoundError` | `not-found` | The object, the file or the task does not exist | Create it, or read again |
| `NotLoadedError` | `invalid` | A property reached a link or a kind that the view did not load. The code is `bigip.view.not-loaded`. It names the call that loads it: `device.extend`. No I/O took place. | Load it, then read the property again |
| `ConflictError` | `conflict` | The object exists, a lock is held, or a fence exists | Read again and plan again |
| `LostRaceError` | `conflict` | An attempt of a different run committed the same fence. A subtype of `ConflictError`. | Read the winner |
| `StaleError` | `stale` | The baseline changed after the plan. A stored preview that changed has the code `bigip.preview.changed`. | Read again and plan again |
| `RefusedError` | `refused` | The device examined the change and refused it. It carries the step and the message ID. | Fix the change |
| `UnavailableError` | `unavailable` | The device or a service did not answer, after the retries | Try later |
| `ExhaustedError` | `exhausted` | A limit of the device or of the caller, after the retries | Try later, or less |
| `DeadlineError` | `deadline` | A phase deadline of the run passed before an effect was possibly delivered. A limit of a wait is the native timeout of the language, never this type. | Try with more time |
| `CancelledError` | `cancelled` | The caller cancelled. Before admission, nothing was sent. After admission, only the wait stopped: the run continues, and the field `run` has its handle. A language with a native cancellation gives that in place of this type. | Nothing before admission. After it, wait for the run, or stop it. |
| `InDoubtError` | any | An effect was possibly applied. It carries the run. | Keep the run ID; `run.outcome()` later. Never send again. |
| `PartialError` | any | Some items or participants failed and others succeeded. It carries each outcome. | Handle each item |
| `IntegrityError` | `integrity` | A digest, a readback, an audit or an invariant does not agree, or the device does not prove its identity | Stop, and report |
| `InternalError` | `internal` | A fault in the library | Report it |

`InDoubtError` and `PartialError` are not classes. They wrap the problem of the last cause, with its class. In each language they are separate types, because a program must handle them in a different way.

**Never retryable by type.** `InDoubtError` and `PartialError` never match a retryable class, or a built-in network or timeout type. A retry helper that matches such a type would send a possibly delivered change again, such as Terraform `retry.RetryContext`, Kubernetes `IsConnectionReset` or a check of `net.Error.Timeout()`. Thus:

- The class of the last cause is in the field `last_attempt`, not in the type. `InDoubtError` extends only the base type of the library and the [base of the language](#built-in-base-types).
- When the deadline of a run passes after an effect was possibly delivered, the wait gives `InDoubtError`, not `DeadlineError`. A cancellation or a timeout of a wait is not the deadline of the run. It stops only the wait, as [async calls](async-calls.md#rules-for-every-language) say.
- Where a match walks the cause chain, as `errors.Is` and `errors.As` do in Go, `InDoubtError` does not unwrap to its cause, and `PartialError` does not unwrap to its items. `PartialError` gives each item through `outcomes`. Elsewhere, the cause stays in the native chain, for the trace.
- One function, `retryable`, is the only correct question, with the name in the style of each language. It is true only when the class and the delivery permit a second try of the same request, by the [retry class](#retry-classes). It is false for `InDoubtError`, `PartialError`, `IntegrityError`, `InternalError` and `UnauthenticatedError`. Another login with a refused password can lock the account. A retry helper that walks the cause chain, such as Spring Retry with `traverseCauses`, must use this function.

Some results are not errors:

- `resolve` gives an [outcome](layers.md#the-parts), not an error. `Committed` and `Satisfied` are results of `commit` too. `Satisfied` gives no ownership, so an inverse never deletes what another writer made. `commit` gives an error for each other outcome: `NotCommitted` gives the error of its cause, such as `StaleError`, or `UnavailableError` with the delivery `not-sent`. `Refused` gives `RefusedError`, `LostRace` gives `LostRaceError`, and `InDoubt` gives `InDoubtError`.
- A read with a gap in its coverage returns its observations and the gap. A read with nothing returns `Unknown` with a reason.
- A warning of tmsh, a weaker guarantee in a preview, and a skipped field are warnings on the result. They are never errors.

### Structured fields

Every error has the same fields in every language, with the names in the style of the language.

| Field | Content |
|---|---|
| `code` | A stable code with a namespace, such as `bigip.lock.held` or `bigip.waf.transaction-ignored`. The catalogue lists every code. |
| `class` | One value of the taxonomy |
| `message` | One redacted line for a person. Its text can change between versions. |
| `retry` | The advice: `never`, `refresh`, `after-delay` with the delay, `inspect-attempt` or `operator-action` |
| `delivery` | `not-sent`, `maybe-delivered` or `answered`, from the transport |
| `operation` | The name of the operation, such as `adaptor.commit`, and the IDs of the call and the attempt |
| `target` | The object, the key and the field path |
| `run` | The handle of the run, when a wait stopped after admission |
| `device` | The authority, the name of the address, the build and the account |
| `source` | The layer, the driver and the transport |
| `native` | The HTTP status, the message ID, the native kind and the redacted native text. For people and tests only. `os_error` is the POSIX name of the network error of this host, such as `ECONNREFUSED`, and is there only when the transport had one. |
| `attempts` | The number of tries, and for each try its time, class and delivery |
| `attempt` | For `InDoubtError`: an opaque reference to the attempt. Its text, for a person only, names the native transaction or task. The receipt stays in the journal. |
| `audit` | For `InDoubtError` and `IntegrityError`: the [audit](layers.md#audit-after-recovery) of the readback, with the three values of each field |
| `outcomes` | For `PartialError`: each item or participant with its result or its error |
| `last_attempt` | For `InDoubtError`: the class, the delivery and the cause of the last try. It never changes the type of the error. |
| `evidence` | An optional reference to the evidence |
| `cause` | The error of the layer below, in the native chain of the language |

- **Redaction.** No field holds a secret value, a bearer token or a password. A `SecretToken`, which is a reference to a secret, can be in `target`. A tmsh line that held a secret is replaced by its kind and field.
- **Stable values.** `code`, `class`, `retry` and `delivery` are part of the API. A new code can come in a minor version. A program that does not know a code handles its class.
- **Open values.** The classes and the outcomes are open sets. A binding that gets a class or an outcome that it does not know gives it as `Unknown`, with the text, and never as a retryable class.
- **Two properties, not one.** `delivery` is a property of one exchange. `InDoubtError` is a property of an effect, and it can wrap a failed exchange of any class.
- **Advice from the phase.** `retry` comes from the phase, the operation and the proof, not from the class alone. A held lock gives `after-delay`. A changed baseline gives `refresh`: read and plan again. A possible effect gives `inspect-attempt`. A retry helper reads the advice of the outcome now.
- **Native types where the meaning is the same.** A missing key in a local collection is `KeyError` in Python and `NoSuchElementException` in Java, not a class of this library. The classes are for the device, the plan and the run.
- **The catalogue.** An error part of the catalogue lists each code with its class, its retry advice, its message template, and the native message IDs and statuses of each driver that map to it. The bindings, the manuals and the tests are generated from it.
- **Message IDs.** A driver gives the message ID as it is. The adaptor gives the driver a classifier, which sets the code and the class of each known ID from the catalogue. The IDs and their evidence are in a private pack. A public build classifies by the HTTP status only.

### Errors of a secret

An error about a secret has a [reason](../../bindings/protocol/docs/secrets.md#reasons) and the token. Each reason has a class of the taxonomy, so a program handles it as any other error:

| Reason | Type |
|---|---|
| `no_resolver`, `not_found` | `MissingInputError` |
| `unknown_secret`, `unknown_source`, `invalid_location`, `invalid_token`, `invalid_value` | `InvalidError` |
| `not_allowed` | `DeniedError` |
| `resolver_failed` | `UnavailableError`. The error of the resolver is the native cause only in the same process. |

Resolver codes use the reason with hyphens, such as `bigip.secret.not-allowed`.
A checked write of the password of an `ltm/monitor/http` or `ltm/monitor/https` refuses a value with a
double quote or a backslash as `bigip.secret.invalid-value`, and sends no value.
BIG-IP 21.1.0.4 adds a backslash before each one, through REST and tmsh, and no
readback shows it. The raw calls of a driver do not have this check.
Each secret of a declaration, and each secret in a document for Declarative
Onboarding, has the same check. The Declarative API answers 200 and changes such
a password. Declarative Onboarding accepts the request and can then roll it back.
Checked writes report device refusal, uncertain delivery and verification failure
through the transaction's error or outcome. A cleartext readback is an integrity
failure with code `bigip.secret.not-encrypted`.

A Declarative Onboarding task that failed settles a deployment as `refused`, code
`bigip.commit.failed`, if both of these are true:

- The message of the task ends in `rolled back`.
- The version, the identity, the objects of the DO inspection, and the VLANs, self
  IPs, routes, tunnels and modules are the same as before the send.

Otherwise the deployment stays in doubt, because a rollback of DO can leave objects
behind. Its run then stops each other deployment in the same journal with
`bigip.lock.held`. A later deployment by another tool or journal settles it: when the
latest DO task is another one that succeeded, the run ends as `lost-race`. This is also
how a run of an older version ends, which has no record of the device before the send. The check compares names and module levels, not each value. The error has the
result code and the message ID of BIG-IP. It does not have the text, which can hold
values of the document. A failed task does not stop the next preview, which then has a
note about it. A task that still runs does.

### Native form in each language

The rules are the same in every language:

- The class gives a native type, and the type is in a hierarchy under one base type.
- Where the language has a built-in type with the same meaning, the binding type is also that type. A program that knows only the built-in type still handles it.
- The fields are typed and read-only. A binding does not add fields at run time.
- The native cause chain holds the error of the layer below. A foreign exception of a callback is the cause only in the same process, and its text is redacted, as [secrets](secrets.md#the-path-of-a-value) say.
- A batch failure uses the native type for many errors.
- A native cancellation and a native timeout map to the `Call` of the wait, in both directions, and to the request only before admission. The run has its own deadlines, from the transaction, so a cancelled wait never reaches the drivers of the run.
- Each type also extends the [built-in type](#built-in-base-types) of the language with the same meaning.

#### Rust

```rust
#[non_exhaustive]
pub enum Error {
    Invalid(Problem), Unsupported(Problem), MissingInput(Problem),
    Unauthenticated(Problem), Denied(Problem), NotFound(Problem),
    Conflict(Conflict), Stale(Problem), Refused(Refused),
    Unavailable(Problem), Exhausted(Problem), Deadline(Problem), Cancelled(Problem),
    InDoubt(InDoubt), Partial(Partial), Integrity(Problem), Internal(Problem),
}
pub type Result<T, E = Error> = std::result::Result<T, E>;

match tx.commit() {
    Ok(outcome) => report(outcome),                   // Committed or Satisfied
    Err(Error::InDoubt(doubt)) => keep(doubt.run()),  // run.outcome() later
    Err(Error::Conflict(c)) if c.lost_race().is_some() => plan_again(),
    Err(e) if e.retryable() => schedule(e),            // false for InDoubt and Partial
    Err(e) => return Err(e.into()),
}
```

- `Error` implements `std::error::Error`, `Display` and `Send + Sync + 'static`. `source()` gives the cause. `problem()` gives the fields of each variant.
- Each variant holds a struct with typed accessors. `Problem` is boxed, so `Result<T>` stays small.
- Each layer crate has its own error, such as `transport::Error` and `driver::rest::Error`, with `From` into `Error`. A public signature above the adaptor uses only `bigip_control::Error`.
- The enums are `non_exhaustive`, so a new class is not a breaking change.
- `Error::retryable()` gives the answer of the [rule](#one-taxonomy). `InDoubt` converts to `io::ErrorKind::Other`, never to a kind of a network failure or a timeout.
- `From<Error> for std::io::Error` uses the [kind](#built-in-base-types) of the class and keeps the error, so `get_ref` and `downcast` give it back. A file stream of file transfer returns this `io::Error`, as `Read` and `Write` require.

#### Python

```python
try:
    tx.commit()
except bigip.InDoubtError as e:
    keep(e.run.id)                       # adaptor.run(id).outcome() later; never sends again
except bigip.LostRaceError as e:
    log.info("attempt %s won", e.winner)

try:
    estate_tx.commit()
except* bigip.RefusedError as group:     # a PartialError is an ExceptionGroup
    for e in group.exceptions:
        print(e.device, e.target, e.native.message_id)
```

- `BigipError(Exception)` is the base. Each type also extends its [built-in type](#built-in-base-types), such as `class NotFoundError(BigipError, LookupError)` and `class UnavailableError(BigipError, ConnectionError)`.
- The fields are read-only properties with type hints, over one private record. There are no `__slots__` on exceptions and no `__getattr__`.
- The library raises with `from cause`, so the traceback shows each layer.
- `PartialError` is a subclass of `ExceptionGroup`, so `except*` works, and it overrides `derive`. The floor is Python 3.11.
- `except*` matches the items of a `PartialError`, not the group. An `UnavailableError` item tells only about that item. A retry of the whole request after it is safe only with the same request ID, which finds the same run. A handler can retry one item when `retryable` permits it. It does not send the batch again.
- `InDoubtError` extends only `BigipError`, never `ConnectionError`, `TimeoutError` or `OSError`. `BigipError.retryable` gives the answer of the [rule](#one-taxonomy).
- In async code, an `asyncio` cancellation stops the wait at once and propagates as `asyncio.CancelledError`. After a submit, the run continues in the core, and `tx.run` finds its outcome. See [async calls](async-calls.md#rules-for-every-language).
- The current `DriverError`, `ChangeError`, `LinkError`, `EditError`, `PlanBlockedError`, `SecretError`, `DeclarationError`, `ApplyError`, `ObjectNotFoundError`, `NotRecognisedError` and `ProjectionUnavailableError` become types of this hierarchy, and `SecretError` maps by its reason, as [errors of a secret](#errors-of-a-secret) say, with aliases for one minor version.

#### Go

```go
_, err := tx.Commit(ctx)
var doubt *bigip.InDoubtError
switch {
case errors.As(err, &doubt):
    keep(doubt.Run.ID)
case errors.Is(err, bigip.ErrLostRace):
    planAgain()
case bigip.Retryable(err):                        // false for InDoubtError and PartialError
    retryLater()
}
```

- `*bigip.Error` holds the fields. Each class has a sentinel, such as `bigip.ErrNotFound`, and `Error.Is` matches it, so `errors.Is` works through wraps.
- `InDoubtError`, `RefusedError` and `PartialError` are separate types for `errors.As`.
- `InDoubtError` unwraps only to `bigip.ErrInDoubt`, and gives the cause through `LastAttempt()`. Thus `errors.Is(err, context.DeadlineExceeded)` and `net.Error.Timeout()` are false for it. `PartialError` gives `Outcomes()` and has no `Unwrap`.
- `bigip.Retryable(err)` gives the answer of the [rule](#one-taxonomy).
- For the other types, `Unwrap()` gives the cause. `Is` also matches the [standard errors](#built-in-base-types) of the same meaning, such as `context.DeadlineExceeded`, `context.Canceled` and `errors.ErrUnsupported`.
- A function returns an error value. The library never panics across its API.

#### Java

```java
try {
    tx.commit();
} catch (InDoubtException e) {
    keep(e.run().id());
} catch (BigipException e) {
    switch (e) {
        case LostRaceException l -> planAgain(l.winner());
        case RefusedException r  -> log.warn("{} {}", r.target(), r.nativeInfo().messageId());
        default -> throw e;
    }
}
```

- `BigipException` extends `RuntimeException` and is `sealed`, so a `switch` over its subtypes can be complete. The subtypes are the taxonomy. Java has single inheritance, so the base is the library type, and a JDK type comes only at a [contract](#built-in-base-types): an iterator, a stream or a future.
- The fields are record-style accessors. `getCause()` gives the cause.
- A `CompletableFuture` completes with the same exception, and the blocking API removes the `ExecutionException` of `get`. An interrupt stops a blocking wait, keeps the interrupt flag and throws the JDK `CancellationException`, as a cancelled future does. `tx.run` has the handle. The run continues, as [async calls](async-calls.md#rules-for-every-language) say.
- `PartialException` gives each outcome, and adds each failure as a suppressed exception.
- `BigipException.retryable()` gives the answer of the [rule](#one-taxonomy).

#### TypeScript and JavaScript

```ts
try {
  await tx.commit({ signal });
} catch (e) {
  if (e instanceof InDoubtError) keep(e.run.id);
  else if (e instanceof RefusedError) console.warn(e.target, e.native.messageId);
  else throw e;
}
```

- Each class extends its [built-in type](#built-in-base-types), such as `PartialError extends AggregateError` and `InvalidError extends TypeError` or `RangeError`, with `name`, `cause` and readonly fields. `BigipError` checks a brand in `Symbol.hasInstance`, so `instanceof BigipError` matches every type.
- `kind` and `class` are closed string unions. Test `kind` first: an error in doubt keeps the class of its last try, so `class` alone does not select one type. After `kind === "error"`, TypeScript narrows on `class`. `AnyBigipError` is the union of all the classes. A class that the package does not know gives an `UnknownBigipError` with the class `unknown`, which is never retryable. `isBigipError` works when two copies of the package are loaded and `instanceof` does not.
- A rejected promise carries the error.
- `isRetryable(e)` gives the answer of the [rule](#one-taxonomy). `InDoubtError` never has the name `TimeoutError` or `AbortError`.
- An `AbortSignal` stops the wait, and the promise rejects with `signal.reason`. The run continues, as [async calls](async-calls.md#rules-for-every-language) say. A deadline before an effect was possibly delivered gives an error with the name `TimeoutError`, and after it `InDoubtError`.

#### Tcl

```tcl
try {
    $tx commit
} trap {BIGIP IN-DOUBT} {message options} {
    keep [dict get [lindex [dict get $options -errorcode] 3] run]
} trap {BIGIP CONFLICT bigip.lock.held} {} {
    after 5000 [list retry_release]
}
```

- `-errorcode` is `{BIGIP <TYPE> <code> <fields>}`. `<TYPE>` is the class in capitals, or `IN-DOUBT` or `PARTIAL`. `<fields>` is a dictionary, with the class in it, in a native object type that keeps its typed values behind its string form. `outcomes` has the name and the error of each item of a partial error.
- `trap` matches on a prefix, so a program can match a class or one code.
- `-errorinfo` shows the stack of each layer. `interp cancel` stops the wait of a blocking call at its next check, with the error of Tcl itself, `TCL CANCEL`. `$tx run` has the handle. The run continues. A test proves this for Tcl, the JVM and Python before the bindings claim it.
- `bigip::retryable $options` gives the answer of the [rule](#one-taxonomy).

#### Ruby

- `BigIP::Error` is a module. Each class extends its [built-in class](#built-in-base-types) and includes the module: `class BigIP::NotFoundError < KeyError; include BigIP::Error; end`. `rescue BigIP::Error` catches every type, and `rescue KeyError` catches this one.
- The fields are `attr_reader`. Ruby sets `cause` when the library raises in a `rescue`.
- `BigIP::InDoubtError#run` gives the run, and `run.outcome` finds the outcome later. `InDoubtError` extends `StandardError`, never `IOError` or `Timeout::Error`.
- `BigIP::Error#retryable?` gives the answer of the [rule](#one-taxonomy).

#### C

```c
bigip_error *err = NULL;
if (bigip_tx_commit(tx, &err) != BIGIP_OK) {
    if (bigip_error_class(err) == BIGIP_CLASS_CONFLICT) { /* ... */ }
    if (bigip_error_is_in_doubt(err)) keep(bigip_error_run_id(err));
    fprintf(stderr, "%s: %s\n", bigip_error_code(err), bigip_error_message(err));
    bigip_error_free(err);
}
```

- A function returns a `bigip_status`, and an error object through an out parameter. There is no global state, so the library is safe in threads. C has no error types to extend; `bigip_error_errno` gives the nearest `errno` value for code that wants one.
- Accessor functions give each field. `bigip_error_cause` gives the next error in the chain, and `bigip_error_outcome_name` and `bigip_error_outcome_error` each item of a partial error. The caller frees the error.
- `bigip_error_retryable` gives the answer of the [rule](#one-taxonomy). `bigip_error_errno` gives no `errno` of a network failure or a timeout for an error in doubt.

#### C++

- `bigip::error` is a mixin with the fields and `error_code()`, which gives a `std::error_code` in the category `bigip::category()`. The name is not `code()`, because `std::system_error` has a `code()` too, and a class that derives from both would be ambiguous. Each class derives from its [standard type](#built-in-base-types) and the mixin, such as `class not_found_error : public std::out_of_range, public bigip::error`.
- Each call throws. There is no second form with a result type: code that does not use exceptions uses the C API. The floor of the binding is C++17.
- `std::throw_with_nested` keeps the cause, and `std::rethrow_if_nested` gives it.
- `bigip::error::retryable()` gives the answer of the [rule](#one-taxonomy). The `std::error_code` of an error in doubt is in the category of the library, never `errc::timed_out` or a network `errc`.

#### Swift

- Each error class is a case of `BigipError`, an `enum` that conforms to `Error`, with the [structured fields](#structured-fields) as associated values. A `do`/`catch` with a pattern matches a class: `catch BigipError.inDoubt(let detail)`.
- An async call is `async throws`. A cancelled `Task` stops the wait and throws `CancellationError`, the error of the language. It has no fields, so the handle is on `tx.run`. The run continues, as [async calls](async-calls.md#rules-for-every-language) say.
- `retryable` is a property of `BigipError`. An error in doubt is never a `URLError`.
- The Swift binding is a proposal. Its contract is written now so that the C ABI gives what it needs: typed outcomes and a handle of each run.

### Built-in base types

Where a language has built-in error types, each type of the taxonomy also extends the built-in type with the same meaning. A program that catches only the built-in type still handles the error. A program that catches the base type of the library gets every error.

| Type | Python | Ruby | TypeScript | C++ | Go: `errors.Is` also matches | Rust: `io::ErrorKind` |
|---|---|---|---|---|---|---|
| `InvalidError` | `ValueError` | `ArgumentError` | `TypeError` for a wrong type, `RangeError` for a value out of range | `std::invalid_argument` | | `InvalidInput` |
| `UnsupportedError` | | | | `std::system_error`, `errc::not_supported` | `errors.ErrUnsupported` | `Unsupported` |
| `MissingInputError` | `LookupError` | `KeyError` | | `std::runtime_error` | | `InvalidInput` |
| `UnauthenticatedError` | `PermissionError` | | | `std::system_error`, `errc::permission_denied` | | `PermissionDenied` |
| `DeniedError` | `PermissionError` | | | `std::system_error`, `errc::permission_denied` | `fs.ErrPermission`, for a file | `PermissionDenied` |
| `NotFoundError` | `LookupError`; `KeyError` from a mapping; `FileNotFoundError` for a file | `KeyError` | | `std::out_of_range` | `fs.ErrNotExist`, for a file | `NotFound` |
| `ConflictError` | `FileExistsError` for a file | | | `std::runtime_error` | `fs.ErrExist`, for a file | `AlreadyExists` |
| `StaleError`, `RefusedError` | | | | `std::runtime_error` | | `Other` |
| `UnavailableError` | `ConnectionError` | `IOError` | | `std::system_error`, with the `errc` of the cause, such as `connection_refused` | | The kind of the cause, such as `ConnectionReset` |
| `ExhaustedError` | | | | `std::system_error`, `errc::resource_unavailable_try_again` | | `ResourceBusy`, or `QuotaExceeded` for a limit |
| `NotLoadedError` | `LookupError` | `KeyError` | | `std::out_of_range` | | `NotFound` |
| `DeadlineError` | | | | `std::runtime_error` | | `Other` |
| `CancelledError` | | | name `AbortError` | `std::system_error`, `errc::operation_canceled` | `context.Canceled` | `Interrupted` |
| `InDoubtError` | `BigipError` only | `StandardError` | `Error` | `std::runtime_error` | `bigip.ErrInDoubt` only | `Other` |
| `PartialError` | `ExceptionGroup` | | `AggregateError` | `std::runtime_error` | | `Other` |
| `IntegrityError` | | | | `std::runtime_error` | | `InvalidData` |
| `InternalError` | `RuntimeError` | `RuntimeError` | | `std::logic_error` | | `Other` |
| Every other type | `BigipError` only | `StandardError` | `Error` | `std::runtime_error` | | `Other` |

**Rules.**

- **Same meaning only.** A binding extends a built-in type only when the meaning is the same, and only when the default catch of the language catches it. An error in doubt never has the meaning of a network failure or a timeout, because a program tries those again. It never extends Python `NotImplementedError` or a `BaseException` such as `asyncio.CancelledError`, Ruby `NotImplementedError`, `ScriptError` or `SecurityError`, or Java `Error`.
- **One catch for all.** Each language keeps one type that catches every error, by its own means:
  - Python: multiple inheritance from `BigipError` and the built-in type.
  - Ruby: each class extends the built-in class and includes the module `BigIP::Error`. `rescue BigIP::Error` matches a module.
  - TypeScript: each class extends the built-in class and has a brand. `BigipError` has a static `Symbol.hasInstance` that checks the brand, so `instanceof BigipError` is true for a `PartialError` that extends `AggregateError`, and across two copies of the package.
  - C++: `bigip::error` is a mixin that holds the fields and does not derive from `std::exception`. Each class derives from one standard type and the mixin, so `catch (const std::exception&)` has one path and `catch (const bigip::error&)` also works.
  - Java has single inheritance and catches only classes. Thus `BigipException extends RuntimeException` is the base of every type, and a JDK type comes only at a contract of the JDK.
  - Go matches with `errors.Is` on the sentinels in the table. Rust converts to `io::Error` with the kind in the table, and keeps the error inside it.
- **Contracts of the language.** An object that implements a native interface raises the error of that interface, with the library error as its cause or as itself:
  - A view used as a mapping: Python `KeyError`, Java `NoSuchElementException` from an iterator, C++ `std::out_of_range` from `at`.
  - A file stream of [file transfer](layers.md#files-and-artefacts): Python `OSError` types, Java `IOException` types, Rust `io::Error`, a Tcl channel with a `POSIX` error code.
  - A future: Java `CancellationException` and `ExecutionException`, with the library error as the cause.
- **Python details.**
  - Exception classes have no `__slots__`, because a class with slots cannot also extend `OSError`. The fields are read-only properties over one private record. There is no `__getattr__`.
  - A type that extends `OSError` sets `errno` and `strerror`, such as `ECONNREFUSED` for a refused connection.
  - `PartialError` overrides `derive`, so `except*` keeps the type in each part.

<a id="across-the-bridge"></a>

### Across the language boundary

The native protocol carries the complete error record.

```json
{"version": 1, "error": {"code": "bigip.lock.held", "class": "conflict", "retry": {"advice": "after-delay", "seconds": 30},
  "delivery": "answered", "message": "the lock of /Payments/checkout is held",
  "operation": {"name": "adaptor.prepare", "call": "c-41", "attempt": "a-7"},
  "target": {"object": "/Payments/checkout", "field": null},
  "native": {"status": 409, "message_id": "01020066"}, "attempts": [...], "cause": {...}}}
```

- Each binding makes its native error from this record. No binding decides a class from a code or a message.
- The protocol uses codes of the taxonomy, such as `bigip.edit.refused`, `bigip.deploy.blocked` and `bigip.read.failed`.
- The binding protocol projects `refused`, `exhausted` and `internal` as `Rejected`, `Busy` and `Unrecognised` for SDK error details.

## Tests

- **Driver.** Recorded replies give each status, message ID, closed connection and lost reply. Each gives the correct class, delivery and second try.
- **Transport faults.** A fixture transport closes, delays or loses each exchange at each point. A `once` operation is never sent two times. A `read` succeeds after a fault in its budget.
- **Replays.** After a lost reply, a `replace` is not sent again, and a `create` that finds an equal object gives no ownership and no inverse delete.
- **Cancellation.** In each binding, a cancelled wait gives the native cancellation of the language at once, or `CancelledError` with the field `run` where the language has none. `tx.run` has the handle. The run continues, and `run.outcome()` gives it. A timeout of the wait gives the native timeout of the language, and a second submit with the same request ID gives the same run and sends nothing again.
- **Not retryable.** For each binding, an error in doubt after a lost connection and after a deadline does not match a retryable class or a built-in network or timeout type, through the native match of the language. `retryable` is false for it.
- **Lab.** The tests of [transactions](layers.md#transactions) drop the connection in each phase, and restart the REST service during a commit. Each gives a known outcome or `InDoubtError` with a receipt that resolves.
- **Bindings.** One table of error fixtures goes through every binding. Each binding gives the same type, the same fields and the same cause chain. A binding test also checks each built-in type and native contract in the table of [built-in base types](#built-in-base-types), such as `LookupError` and `context.DeadlineExceeded`.
