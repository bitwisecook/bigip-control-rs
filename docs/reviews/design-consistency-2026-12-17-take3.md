# Design consistency review, take 3 (2026-12-17)

Three independent readers read the design pages as they were on disk on 2026-12-17, with the uncommitted edits of the other sessions. Each reader had one area: transactions and errors; the API, the catalogue, the model and planning; the bindings, async calls and secrets. The readers did not see the earlier reviews or the answers to them. Each finding was checked again in the pages. The line numbers are of that working copy.

All links and anchors resolve, and no step number points at a step that does not exist. The findings are about meaning.

**Verdict.** Not ready for the first vertical slice. The path of the slice has two write APIs, a `preview` that is pure on some pages and reads the device on others, two contracts for the observation provider of the customer, no one outcome for a baseline that changes after admission, and a cancellation model that the error taxonomy does not match. Most other findings are names and owners to align in `workspace.md`, `object-model.md` and `api/adapter.md`.

## P0: they block the first slice

**Status.** All seven were settled on 2026-12-17, so the line numbers below are of the pages before these changes:

1. The transaction is the surface for a program, and `ChangeExecutor` is the port behind it, with a table that maps each call. The executor's `check` is now `qualify`; `tx.check()` stays the pure list of reasons. The transaction takes or makes the request ID, and `submit` takes an approval when the policy needs one.
2. `preview` is pure and synchronous in every layer. `tx.load()` reads the baseline of the footprint, and a preview gives each input that it lacks as a requirement.
3. A provider of the customer has two entries, a user driver through `Source` and an `ObservationSource`, which meet at the observations. Both register with `adaptor.add_source`. The slice uses an `ObservationSource`, and writes through the REST driver.
4. After admission, a material change ends the run with `NotCommitted` and `StaleError` and the new preview. A change that is not material continues with a new attempt. "Errors of a commit" has rows for both.
5. A cancellation or a timeout maps to the `Call` of the wait, and to the request only before admission. The run has its own deadlines. `CancelledError` covers a stopped wait, with the field `run`, where the language has no native cancellation. The handle is on `tx.run`. A second submit with the same request ID finds the same run.
6. `Outcome` gains `Satisfied`. `NotCommitted` carries its cause and no longer overlaps `Refused`, and a winner from the same run is `Committed`. The execution contract maps each worker result and wire form to `Outcome`, with one spelling of delivery.
7. The figure has `execution --> adaptor` and `facade --> execution`. `adaptor.transaction` is in the facade. Units and `Transactions` belong to the adaptor; admission and the decisions on locks and fences belong to execution.

1. **Two write APIs for one device.**
   - `api/adapter.md:76-86`: `ChangeExecutor` with `check(preview, scope)`, `submit(ref, approval, requestId)`, `status` and `resume(handle, budget)`. `api/conformance.md:16` uses this path.
   - `layers.md:1024-1026`: `tx.submit()`, `tx.prepare()`, `tx.commit()`, with no approval and no request ID in the call. `layers.md:1153` still says that the program has a request ID before it submits.
   - Recovery is `resume` in one place and `run.wait()`, `resolve` and `adaptor.recover()` in the other (`layers.md:1131-1133`).
   - `check` has two meanings. `layers.md:998` and `:1148`: `tx.check()` gives the reasons, with no I/O. `api/adapter.md:84`: `check` refreshes the dependencies and qualifies.
   - Fix: one surface for qualification, admission, submission and recovery, with the request ID and the approval. Make the other an alias or remove it. Rename one `check`.

2. **`preview` is pure and also reads the device.**
   - Pure: `layers.md:622` "does no I/O", `layers.md:1717`, `api/adapter.md:30` and `:59`.
   - Reads: `layers.md:1015` "reads the baseline of the footprint", `layers.md:990` "reads and plans", and `layers.md:1148`, which lists `preview` as I/O. `api/adapter.md:40` calls it synchronously.
   - Fix: keep `preview` pure and synchronous, and give the read of the baseline its own step, such as `load`. Correct `:990`, `:1015` and `:1148`.

3. **The observation provider of the customer has two contracts, and no registration.**
   - The slice needs it (`layers.md:1667`).
   - `layers.md:591-612`: one interface, `Source::read(ReadPlan) -> Batch` of `Input`, and a user driver gives `Input`.
   - `api/README.md:56-59` and `api/adapter.md:63`: `ObservationSource`, whose `observe` and `scan` give a canonical `Observation`. `layers.md` never names it.
   - `async-calls.md:13` registers only a driver, a resolver, an evidence provider and an estate function.
   - Fix: say which entry the slice uses, how each one becomes a view, and where the provider registers, with its typed outcomes.

4. **No one outcome for a baseline that changes after admission.**
   - The slice must prove "a safe refusal… for an overlapping writer" (`layers.md:1666`).
   - At submit: `StaleError`, nothing sent (`layers.md:1024`, `:1034`).
   - After admission: a new qualification, and the run continues (`layers.md:858`), or the driver refuses with no named outcome or class (`layers.md:859`).
   - Fix: one row in "Errors of a commit" for a change after admission: the outcome, the error, and when the run continues by itself.

5. **Cancellation: the `Call`, the wait, and the error after a submit.**
   - `errors.md:143` and `layers.md:1403`: a native cancellation maps to the `Call`, down through every layer. `async-calls.md:17` and `layers.md:1131`: it stops the wait, never the run.
   - `errors.md:81`: `CancelledError` is "before anything was sent". `errors.md:92`: a cancellation after a possible delivery gives `InDoubtError`. `async-calls.md:18` says it never becomes another error. `async-calls.md:74`, `errors.md:240` and `errors.md:276` give `CancelledException` or `{BIGIP CANCELLED}` after a submit.
   - A timeout of the wait after a submit is a `TimeoutError` in JavaScript (`signal.reason`) and Python (`asyncio.timeout`), against `errors.md:89` and the test at `errors.md:381`.
   - "With the handle of the run" on the error (`errors.md:380`) cannot be met when JavaScript rejects with a primitive `signal.reason`, or for the Swift `CancellationError`, which has no payload.
   - Fix: a native cancellation maps to the wait, and to the request only before admission. The run has its own deadline. Give "the wait stopped, the run continues" its own type or code, apart from the `cancelled` class before a send. Narrow `errors.md:92` to the deadline of the run. Keep the handle on `tx.run`, not on the error. Write the timeout rule and its test again.

6. **The outcome and error model is in three places.**
   - `layers.md:828-834`: `Committed`, `NotCommitted`, `Refused`, `LostRace`, `InDoubt`. `execution-contracts.md:282`, `:287` and `:306-307` give two more vocabularies. Delivery is `maybe_delivered` there and `maybe-delivered` in `errors.md:112`.
   - `NotCommitted` has no error type (`errors.md:98`). One of its cases is a success: the desired state is already there (`layers.md:930`). It also overlaps `Refused` (`layers.md:830-831`).
   - A `LostRace` against an earlier attempt of the same run is a commit, not an error (`execution-contracts.md:387`, `errors.md:98`).
   - Fix: one table from the results of the worker and the wire form to `Outcome`, one spelling of delivery, a named error for `NotCommitted`, a result without ownership for "already there", and `Committed` for a race that the same run won.

7. **No owner and no edge from the adaptor to execution.**
   - The figure has `adaptor --> planner` and `execution --> object`, but no edge between the adaptor and execution (`layers.md:84-91`). `tx.submit()` admits (`layers.md:1024`), and an attempt calls a driver (`layers.md:632`). The CI check refuses an arrow that points up or sideways (`layers.md:351`).
   - `units` and previews are in `planner` (`layers.md:207`), and also under the adaptor, as `Transactions::units` (`layers.md:802-803`, `:837`). Locks are in `execution` (`layers.md:209`), and the adaptor takes a lock again (`errors.md:19`, `layers.md:1122`).
   - Fix: name one crate for `units`, the `Transactions` trait and locks. Draw the edge, or put an admission port in `bigip-call`.

## P1: contradictions and gaps

**Status.** All 27 were settled on 2026-12-17. Items 10 and 15 were settled with the P0 items. In short:

- **Transactions (8–15).**
  - The switch validates its own REST transaction, and the prepare takes the locks first.
  - An apply resolves by its task or an attempt mark, and a revision proves only progress.
  - A coordinator checks each lock before the decision. A lock lost after it goes to the release policy.
  - Execution renews locks until the switch, the abort or the hold limit.
  - `in-place` has its own phase, with an inverse that stays a candidate.
  - Step 8 needs the fences of step 12c.
- **API, model and packages (16–29).**
  - In Rust, `edit` takes a closure with setters, and the generic form is `set(object, path, value)`.
  - A codec plus a driver is a **route** (`ResourceRoute`, `RouteFactory`), so "binding" means only a language package.
  - `workspace.md` now says that it gives the code now, and that the layers page gives the target. Its target-facing lines and its tmsh login shell line are corrected.
  - The order of steps belongs to `bigip-object` and the planner, and `bigip-audit` (on `bigip-object`) is in the layout.
  - The carriers are `TmshCarrier` and `ShellCarrier`.
  - The model types are `ReadCoverage` and `PartitionScope`, and `Facet` gains `Active`.
  - `Adaptor` gives an `Appliance` for each device, and `transaction` is in the table of operations.
  - `observe` reads, and `compare` compares.
  - `bigip-catalogue` depends on `bigip-object`.
  - `device.prepare` became `device.preview`.
  - The resource roles replace `ResourceAdaptor`.
  - Declarative API plans are in its codec.
- **Secrets (30–34).**
  - The bridge path for `write_secret` is a known gap, with limits.
  - A secret has a version from the host, never a digest of `$M$` text.
  - A shared session is an opaque broker reference.
  - `target` can hold a `SecretToken`.
  - A foreign exception is the cause only in the same process, and its text is redacted.

### Transactions and recovery

8. **When a REST transaction opens.** "The preview and the commit use one transaction" (`layers.md:791`). The prepare validates the switch (`layers.md:1050`). "It opens at the switch, not at the prepare" (`layers.md:1140`). Fix: validation is in the switch transaction, just before the commit.
9. **An apply resolved by its revision.** "A higher revision alone is not this proof" (`layers.md:754`), against `layers.md:1088`, `:1120` and steps 12c and 12d (`:1690-1691`). Fix: resolve by the task ID or an attempt mark. A revision proves only progress.
10. **A missing `held` object.** "shows a steal" (`layers.md:1121`), against "is not proof of a steal" (`layers.md:1115`).
11. **A lock lost after the decision.** The release policy decides (`layers.md:1197`), against "The estate then aborts" (`layers.md:1205`). There is no abort after a durable decision.
12. **Renewal between prepare and switch.** The renewal stops when the prepare stops (`layers.md:1111`), but `tx.prepare()` holds the switch for the program (`:1026`), and the lease has a default of 10 minutes (`:1763`). Fix: name who renews, or limit the hold to the lease.
13. **`in-place` and the rule for traffic.** The store and the apply are outside the switch (`layers.md:1075`), but before the switch nothing touches traffic and an abort removes what was staged (`:1055`, `:1132`, `:1036`). Fix: give in-place work its phase, and an inverse in place of a removal.
14. **Step 8 needs step 12c.** Typed writes go through the path in step 8 (`layers.md:1684`), but they need a fence (`layers.md:952`, `execution-contracts.md:357`), which comes in step 12c.
15. **A second lock after a lost connection.** The adaptor takes it again (`layers.md:1122`), but never only because a lease expired while an earlier submission can still arrive (`:1720`). Fix: `resolve` first.

### API, catalogue, model and packages

16. **The Rust edit of the member ratio** has four forms: `set_entry` (`api/adapter.md:39`), `set(object, path, value)` (`layers.md:571`), a closure (`layers.md:996`), and a builder (`shared-catalogue.md:281`).
17. **"Binding" means a codec** at `layers.md:1665` (in the slice) and `api/adapter.md:123`, and in `ResourceBinding` and `BindingFactory` (`api/adapter.md:251-286`), against `layers.md:591`.
18. **`workspace.md` gives the old layout**: `bigip-model` and `bigip-device` (`:92-93`, `:118`), and `bigip-packs` (`:171`). `layers.md:253` removes them, and `layers.md:196` says that it changes the workspace rule.
19. **The owner of the order of steps**: `bigip-model` (`object-model.md:38`, `:271`), against `bigip-object` and `planner` (`layers.md:302`, `:1682`).
20. **Packages that the layout does not have**: `bigip-device` (`api/adapter.md:253`), `bigip-model` (`api/adapter.md:91`), and `bigip-audit` on `bigip-model` (`api/audit.md:7`). Audit has no home in `layers.md:156-194`.
21. **A tmsh login shell**: the request goes as input (`workspace.md:224`), against the exec command (`layers.md:1434`).
22. **Old names of the carriers**: `SshSession` and `TmshTransport` (`api/adapter.md:295-296`), and `TmshTransport` and `ChangeTransport` (`workspace.md:212`, `:222`), against `layers.md:226`.
23. **`Scope`, `Coverage` and `Facet`** have two definitions each (`api/README.md:102`, `:122`, `:126` against `layers.md:552-558`). `Facet` has no `Active`, which `api/audit.md:189` needs.
24. **`Appliance` or `Adaptor`** as the entry type (`api/adapter.md:7`, `:16` against `layers.md:963`, `:1169`). `transaction` is not in the table of operations (`api/adapter.md:49-61`).
25. **What `observe` does**: evidence for a collector or an auditor (`api/adapter.md:54`), the input of the planner (`layers.md:620`), or a comparison (`layers.md:750`), which `api/adapter.md:58` gives to `compare`.
26. **`bigip-object` and `bigip-catalogue`**: the importers have their own dependencies (`layers.md:214`), but both use only the standard library (`layers.md:308`). The direction of the dependency is not stated.
27. **`device.prepare`** is linked (`shared-catalogue.md:261`) but does not exist, and `api/adapter.md:7` says that it can prepare without a journal. Fix: `preview`.
28. **`ResourceAdaptor`** (`workspace.md:254`, `planning.md:183`) against the split roles in `api/adapter.md:166-173`, `:264-269`.
29. **Declarative API plans in the planner** (`layers.md:180`, `:231`), but the planner never gives native forms (`layers.md:208`, `:636`).

### Secrets and bindings

30. **Secret values in the JSON of the bridge.** `layers.md:652` says that a value never goes into the JSON of the bridge. The library drivers send it there today: `bindings/js/management.mjs:1323`, `bindings/java/src/io/github/bitwisecook/bigip/SecretWriter.java:61`, `bindings/go/secrets.go:368`, `bindings/ruby/lib/bigip/managed.rb:95`. The compatibility process for Go without cgo (`async-calls.md:125`) would also carry it. `secrets.md` has no rule for the bridge. Fix: one rule in `secrets.md`, and the current path as a known gap.
31. **The digest of an encrypted value as a version** (`layers.md:652`), but the `$M$` text differs on each member and after each write (`secrets.md:41`, `:434`), and a digest is not a version (`secrets.md:212`).
32. **A shared session handle** holds the token (`layers.md:1406`), against an opaque reference to a broker (`secrets.md:170`).
33. **A token in an error.** An error has the token (`secrets.md:116`, `:246`, and the protocol page), against "No field holds a secret, a token or a password" (`errors.md:126`). Fix: write "bearer token" in `errors.md`, and permit a secret reference in `target`.
34. **The foreign exception of a callback.** The binding keeps only its class and redacted text (`secrets.md:173`), against the cause chain (`errors.md:124`, `:194`, `:306`) and the code (`bindings/python/python/bigip_control/drivers.py:177`).

## P2: minor

**Status.** All 25 were settled on 2026-12-17. Items 37, 39 and 41 were settled with the P0 and P1 items. In short:

- **Transactions (35–41).**
  - `PlanChanged` is `StaleError` with `bigip.preview.changed`.
  - `Receipt` gains `Merge` and `Single`.
  - A message ID correlates a reply, and a request ID is the key of a submission.
  - Only the driver sends a stage again. A REST step after a possible delivery is of the class `session`: the driver reads the queue first.
- **Model and API (42–47).**
  - `Origin::Inherited` has a revision in both pages, and the public `Edit` is the list of draft edits.
  - The estate definition says that its "unit" is a selection unit.
  - Codecs are in the adaptor, and the REST transaction is a native operation of the driver.
  - `check` and `adopt` are in the table of operations. Policy content uses `check`.
  - The planner calls in `planning.md` are the calls of `intent.md`.
  - `ObjectId` is the native key and the public `Key`. `UnreadReason`, `Target` and `MissingReason` are defined.
- **Bindings (48–57).**
  - The JavaScript sync entry writes a secret only through a resolver of the library.
  - Rule 4 defers to the place that rule 5 declares.
  - A Python callback runs on the loop of the call that needs it.
  - `adaptor.transaction` does no I/O and is sync in every form. Java is blocking first.
  - `PartialError` uses the `exceptiongroup` backport on 3.10, and `except*` matches items only.
  - The C++ mixin has `error_code()`, and `bigip::result` keeps its type with C++23.
  - `NotLoadedError` is in the taxonomy, and the model uses `SecretToken`.
  - `SecretMap` and `SecretLookup` go to `bigip-call`.
  - The Java package is `io.github.bitwisecook.bigip`.
  - The bridge users match the bindings README.
- **Secrets (58–59).**
  - The resolver of the driver, in the worker, resolves a secret.
  - `errors.md` maps each secret reason to a type, and lists all the current Python error types.

35. `PlanChanged` (`layers.md:581`, `:653`) is not in the taxonomy. It is `StaleError` with `bigip.preview.changed` (`errors.md:76`).
36. `Receipt` has no variant for `Merge` or `Single` (`layers.md:811`, `:821-825`), which can be in doubt (`:882-883`).
37. `next_check: Instant` (`layers.md:833`) cannot go into the journal. Use a wall-clock time.
38. "Request ID" is the key of a submission (`layers.md:1153`, `async-calls.md:16`) and the correlation of each reply (`execution-contracts.md:82`).
39. The Python example (`async-calls.md:39-40`) waits on `tx.run`, which does not exist when the timeout comes before admission.
40. Two layers send a stage by digest again (`errors.md:13`, `:19`, `:31`). A step queued again in a fenced transaction can duplicate a create (`layers.md:796`).
41. When the prepare takes its locks (`layers.md:1048-1050` against `:1111`).
42. Field state and edits differ: `Inherited(ObjectRef)` (`layers.md:478`) against `Inherited(sourceKey, revision)` (`api/adapter.md:135`). The `Edit` of `api/adapter.md:136` has fewer forms than `layers.md:569-578`.
43. "Unit" is a native commit group (`api/README.md:112`) and the smallest thing that the planner selects (`estate-definition.md:202`).
44. Codecs are in the adaptor (`layers.md:591`), in each driver (`:208`), and in the executor (`:1260`).
45. `validate` (`policy-content.md:99`) and `adopt` (`layers.md:1607`) are not in the table of operations.
46. The planner calls differ between `planning.md:178-179` and `intent.md:100-103`.
47. `ObjectId`, `Key` and "Native key" name one thing (`layers.md:1417`, `api/README.md:121`, `naming.md:15`). `UnreadReason` (`layers.md:475`) and `Target::Missing` (`:1633`) are not defined.
48. The JavaScript sync entry refuses every callback (`async-calls.md:109`), so it cannot write a secret. `layers.md:346` says that connected I/O always gives a Promise.
49. Rule 4 says that code of the program never runs on a thread of the core (`async-calls.md:12`), and rule 5 permits any thread (`:13`, `:120`).
50. The loop of a Python callback: the loop of each call (`async-calls.md:46`) or the loop at open (`:49`).
51. Java: the blocking API removes `CompletionException` (`errors.md:240`) or `ExecutionException` (`async-calls.md:70`). `layers.md:344` names only `CompletionStage`, but the blocking `Adaptor` is the main form (`async-calls.md:69`). An async `transaction` returns a future in Java (`:64`) and is sync in JavaScript (`:102`).
52. Python `PartialError` as an `ExceptionGroup` (`errors.md:195`) needs Python 3.11, but the floor is 3.10 and `async-calls.md:149` leaves it open. `except* ConnectionError` matches its `UnavailableError` items, against `errors.md:89`.
53. C++: the mixin `code()` collides with `std::system_error::code()` (`errors.md:304`). `bigip::result` changes type with C++23 (`:305`).
54. `NotLoaded` (`async-calls.md:9`) is not defined. `SecretRef` (`layers.md:456`) against `SecretToken` (`secrets.md:183`, `layers.md:204`).
55. `SecretMap` and `SecretLookup` go to `secrets` (`layers.md:248`), which the planner does not use (`secrets.md:192`), but rehearsals and the browser need the map.
56. The Java package is `com.bitwisecook.bigip.adaptor` (`layers.md:318`); the code is `io.github.bitwisecook.bigip`.
57. Which bindings use the bridge today (`async-calls.md:143` against `bindings/README.md:8-13`).
58. The worker resolves a secret (`layers.md:651`), against "Only the driver has a secret resolver" (`secrets.md:10`).
59. Secret errors (`uncertain`, `not_allowed`, `resolver_failed`) have no class, and `errors.md:198` omits `SecretError`, `DeclarationError`, `ApplyError` and `ObjectNotFoundError`.

## Text that is not committed

Some findings are in the uncommitted edits of other sessions:
- `layers.md:652`, the host bullet on secrets (items 30 and 31).
- `layers.md:581` and `:653`, `PlanChanged` (item 35).
- Steps 12c and 12d at `layers.md:1690-1691` (item 9).
- `errors.md:89`, `:92` and `:381`, the rule that an error in doubt is never retryable (items 5 and 52 in part).

Fix them with those edits, or after they are committed. The other findings are in committed text.
