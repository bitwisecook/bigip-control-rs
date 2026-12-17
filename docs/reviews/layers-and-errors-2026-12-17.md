# Review of the rearchitecture: layers.md and errors.md

Date: 2026-12-17. Scope: [layers.md](../design/layers.md) and [errors.md](../design/errors.md), checked against the pages they depend on (estate definition, estate languages, application schema, naming, planning, secrets, execution contracts, the adaptor API) and against the code in `crates/` and `bindings/`. Two open claims were tested on bigip-lab1. The evidence is private, in `~/src/bigip-extract/extract-21.1.0.4/review/`.

## Verdict

The base is strong. The lab work behind transactions, fences, locks, roles, content forms and apply cycles is rare in this field. Some of the design is better than any BIG-IP tool I know: the delivery certainty that the transport sets and no layer above it changes, the resolution order, the audit after a recovery, `FieldState`, and qualify by role.

The weak points are where the pages meet, not inside any one page:

1. **Copies by digest conflict with identity.** Staged copies of WAF policies, access profiles and iRules change native names. The naming, ownership, adoption and published-name rules do not allow for this. A plan that renames an adopted policy on its first change breaks the promise that adoption keeps names.
2. **Two layers decide the apply cycle.** layers.md says the adaptor runs the cycle by itself, and `tx.prepare()` creates objects. planning.md and the application schema make the apply a planned step. The adaptor would then make naming and ownership decisions below the planner.
3. **Secrets contradict transactions.** The client SSL profile needs its own passphrase. A switch that changes that profile is a "token in a transaction", which secrets.md refuses. Yet secrets.md also says that one transaction can rotate a TLS pair.
4. **The dependency figure does not match the text.** The CI check would enforce the figure, so the missing edges are real bugs: estate to model, execution to adaptor, drivers to the catalogue, and the home of `Call` and `Problem`.
5. **Names collide across the stack.** *binding*, *role*, *unit*, *prepare*, *activation*, *access profile*, *stage*, *release*, *grant* and *adaptor/adapter* each have two to five meanings. This is the largest obstacle to the "cohesive naming" goal.
6. **Swift is missing** from layers.md and errors.md, although estate-languages.md shows it.

The lab gave two results that change the design (see [Lab results](#lab-results)):

- **An LTM policy needs no copy.** A draft that was made before the transaction can be published inside the switch, with the fence, through tmsh and through REST. This works also over a policy that traffic is using.
- **A syntax error does not prove a role refusal.** A module that is not provisioned gives the same tmsh text, `Syntax Error: "apm" unexpected argument`, so the driver rule in layers.md would misclassify it.

## Lab results

Tested on bigip-lab1, 21.1.0.4 build 0.0.3, with only LTM provisioned. A test partition was removed afterwards and nothing was saved.

| Question | Result | Effect |
|---|---|---|
| Can a draft that already exists be published inside a transaction that also creates the fence and switches the virtual server? | Yes, through tmsh input and through REST (`{"command":"publish"}` queued in the transaction). A second attempt with the same fence failed with 409, and the draft stayed unpublished. | An LTM policy belongs in the switch. Only `create-draft` and the edits to the draft are stage steps. |
| Can a published policy that traffic uses be changed in place this way (`create-draft`, edit, then publish in a transaction with a fence)? | Yes, through both drivers. A transaction that failed on its fence left the published policy unchanged and the draft in place. | The LTM policy row of the apply cycles needs no `copy`. Its "Activation" is two objects, the draft and the published policy, not two revisions of one object. |
| What does a command of a module that is not provisioned give? | tmsh exec: exit 1 with `Syntax Error: "apm" unexpected argument`, the same text as a role refusal. REST: 404 `Public URI path not registered`, and for ASM a 400 `java.net.ConnectException: Connection refused`. | The "Errors" rule under [Roles](../design/layers.md#roles) is unsafe as written. See [finding E2](#e2-role-refusals-are-classified-in-the-wrong-layer). |

## 1. Policy lifecycle

### P1. Copies change identity, and nothing owns that change

[Each kind in the switch](../design/layers.md#each-kind-in-the-switch) stages WAF policies, access profiles, iRules and other bodies "as a copy by digest". The switch then moves the references. This is the right way to get atomicity, but a digest name has effects that no page handles:

- **Naming.** naming.md says "there is no built-in default convention", and a name that no rule gives fails validation. A digest name comes from no rule. The `temporary` rule is the nearest one, but it is for swaps.
- **Name bindings and ownership.** A name binding joins a placement to *one* native key at a revision. With copy on write, the native key changes with each release. The ledger, the conflict keys (which are native keys) and the claims all lose track of the object.
- **Adoption.** "An adopted object keeps its name." The first change to an adopted WAF or access policy would rename it.
- **Published names.** WAF policy names are in security event logs, remote logging and SIEM queries. Access profile names are in `session.access.profile`, which branch rules and iRules compare. A rename breaks these without any reference in the configuration.
- **Code references.** An iRule library that other rules reach with `call /P/lib::proc`, or a data group that rules read with `class match`, is named in code. Staging it under a new name needs a rewrite of every caller. Then the callers are copies too.
- **Cascades.** A copy of a WAF policy needs a new LTM policy that names it, because the attach is an LTM policy action. A copy of an access policy needs a copy of the profile, and every item and agent is named after the policy. The design shows each case separately. It needs one rule: *a change to an object in a copy cycle copies each referrer, up to the first referrer that the switch can change in place.*
- **Parent WAF policies.** A child inherits sections from its parent. A change to a parent touches every child, which can belong to other teams, and each child then has its own apply. Neither the copy rule nor ownership covers this blast radius. Verify in the lab how a parent change marks its children before the WAF pack writes parents.
- **Learning and readiness.** layers.md notes that a copy loses learning data. A copy probably also restarts the staging period of each entity, because the start dates belong to the new policy. A mode control from transparent to blocking then waits again. Verify this in the lab.

**Proposal.**

1. Make the identity of a staged copy part of the naming model. Add a `generations` template to the naming policy, with a default such as `{name}~{short-digest}`. A name binding then has a *stable logical name* and a *current generation*, and claims and conflict keys use the logical name.
2. Rank the strategies per kind in the catalogue: `in-switch`, then `in-place-under-lock`, then `copy`. Use a copy only when it is needed. The lab shows that LTM policies are in-switch. Data groups and most LTM objects already are.
3. Make `published-name` and code references *block* a copy, with the alternative `in-place` and its weaker guarantee in the preview.
4. Choose between `copy` and `in-place` for a WAF policy from facts, not by user choice. If the policy learns, or has open suggestions or entities in staging, use `in-place` by default. An approval can override this.

### P2. One owner for apply-cycle decisions

| Page | Who decides the apply |
|---|---|
| layers.md, [What the adaptor does](../design/layers.md#what-the-adaptor-does) | "The adaptor runs each cycle without a request from the program". Step 3 then says that the *planner* groups the stores and adds the apply. |
| application-schema.md, [Policy apply](../design/application-schema.md#policy-apply) | A separate plan step, with its own inverse |
| planning.md, [Step kinds](../design/planning.md#step-kinds) | `Policy apply` is a step kind |
| execution-contracts.md | `apply_policy` is a worker backend operation |
| layers.md, virtual transactions | `tx.prepare()` stages and applies copies, which makes new objects and names |

**Proposal.** The planner owns all of it: grouping, the apply step, its place before exposure, the choice of copy or in-place, the copy cascade and the generation names. These are pure functions of catalogue facts, so they belong in a planner pass. The adaptor *encodes and runs* them, and reads markers. `adaptor.transaction()` then takes a plan whose stage and switch steps are already explicit, so the preview shows every object that the device will get. Change "the adaptor runs each cycle without a request" to "the program never writes an apply step; the planner adds it, and the adaptor runs it".

### P3. Generalise `Activation`

- **The name collides.** application-schema.md says "*activation* means the exposure of traffic". layers.md uses `Activation` for stored and active revisions, and "activation" also for the `copy`/`in-place` setting. Use `ApplyState` for the struct, `apply strategy` for the setting, and keep *activation* for exposure.
- **`pending` collides** with `Pending`, the "known after apply" value in drafts. Rename the field to `unapplied`.
- **Cycles without an apply operation.** AFM rule compilation (application-schema.md: "after rule compilation, which a device can defer") and GTM propagation take effect asynchronously, with no command to start them. Model this as a cycle with `apply: none, effect: converging` and a marker, so the same readback and audit code covers them.
- **Two objects or two revisions.** In an LTM policy, the stored and active forms are two objects (`Drafts/x` and `x`). Let the cycle record say whether the stored form is a revision of the owner or a sibling object.
- **What an apply proves.** "A higher active revision means applied" proves that *an* apply ran after the store, possibly by another writer. That is enough, because an apply takes every stored change. The audit must still check that the stored values at apply time were the plan's values. Say this explicitly in step 6.
- **Session lifetime.** An old access profile copy must stay until the longest session that uses it ends. The retention window must be at least the maximum session timeout of the profile, not only the release window.

### P4. Specific points

- The cycle part, the roles part, the areas and file rules, the command effects, and the host names are all "parts of the catalogue". They are missing from the [parts table](../design/layers.md#the-catalogue). Add them, and say which repository each lives in. Step 15 names two repositories for the cycle part.
- An access copy may need `ng_export`/`ng_import`, which are shell tools for administrators only. Verify in the lab whether a profile and its policy can be copied through tmsh or REST alone. If they cannot, a tenant manager cannot use `copy` for access.
- [Sync groups](../design/layers.md#sync-groups): WAF policies replicate through a setting of their own, not through configuration sync. If that setting is off, a staged WAF copy exists on one member only, and the LTM policy that names it syncs to a peer without it. Until the lab tests replication, `qualify` must refuse a WAF change on a sync-group participant.

## 2. The catalogue across all drivers

### C1. Capabilities need more dimensions, expressed as predicates

A capability record now has: operation, kind or family, driver, schema range and build range. The design already depends on more than that:

| Dimension | Why it matters |
|---|---|
| Transport | Content forms differ between exec, input and merge. Secrets are refused through the shell over REST. The WAF over shell sends a command line. |
| Principal: role, partition and login shell | tmctl, files, UCS, data groups and fences |
| Provisioning and licence | A command of a module that is not provisioned does not exist (see the lab results) |
| Platform | VE or hardware (where the unit key is), vCMP guest, FIPS mode |
| HA state | Some operations differ on a standby |

Enumerating every combination will not scale. Write each record as `subject × operation → predicate over (driver, transport, build, provisioning, principal, platform) → evidence`. `qualify` and `describe` then evaluate the predicate against the session.

### C2. One way to say "cannot"

At present, a driver that cannot do something shows it in eight ways: `Unread(UnreadReason)`, `UnsupportedError`, `DeniedError`, `Coverage` gaps, the `Unknown` content form, `Pending::Unknown`, preview blockers, and "not tested yet" in tables. Make one record, used by all eight:

```rust
pub struct Gap {
    pub subject: Subject,             // kind, field, statistic, operation or facet
    pub reason: GapReason,
    pub evidence: Option<EvidenceRef>,
    pub alternatives: Vec<Route>,     // a driver, transport or principal that can
}
pub enum GapReason {
    NotImplemented,   // the library: a later release can add it
    Untested,         // no evidence yet: a lab run can unlock it
    Protocol,         // the driver or the transport cannot, on any build
    Build,            // this build cannot
    NotProvisioned, NotLicensed,
    Role { role: AccessRole, partition: Partition },
    Policy,           // a rule of the user forbids it
}
```

- `Untested` and `Protocol` must not merge. The first is a backlog item, the second is final. `describe` and the manuals should show them differently.
- `alternatives` lets the preview say "tmsh can do this" or "a manager can do this". The [mechanism by role](../design/layers.md#applications-and-bluegreen-in-one-partition) section already needs this.
- errors.md lists the role under both `UnsupportedError` ("the build, the driver, the role or the module") and `DeniedError`. Choose one: `Denied` for a role, whether `qualify` found it from the grants or the device refused it, with `evidence: catalogue | device`. `Unsupported` covers the rest.

### C3. Identity and namespacing

- **Statistic IDs share the `#` namespace with fields:** `ltm/virtual#default-pool` and `ltm/pool-member#serverside.bytes-in`. A field and a statistic with the same path (`status`, for example) would collide. Put the facet in the ID, as in `ltm/pool-member@statistics#serverside.bytes-in`.
- **Pool members are a `Map` value and also a kind with statistics.** "State and statistics are facets of the same object" requires an addressable object. Say that a map entry that the catalogue declares a *part* has an `ObjectRef` (owner plus key) and can have facets. The WAF section already does this for its parts.
- **The digest with private packs.** One compiled file has one digest. With private packs, two installations have different digests for the same public facts. Use a composite digest (public part plus each pack) so that a public consumer can still check a plan.
- **`bigip-catalogue` is said to use the standard library only.** The *compiler* needs a TOML or JSON parser and generators. Split the runtime loader (std only, binary format) from `bigip-catalogue-compiler`.

## 3. How a driver's incapacity reaches the program

See C2 for the record. Two further rules:

- **Unread fields in reads joined from several drivers.** layers.md says: "if two drivers give different values for one field, the view keeps both". `FieldState` cannot do this: `Known` has one value, and `Origin` has no source, time or revision. Add per-field provenance (`source`, `revision`, `read_at`) and a state `Disagreed(Vec<Known>)`. A comparison or plan that meets `Disagreed` blocks, as it does for `Unread`.
- **Revisions across drivers.** REST has one device-wide `generation` counter. tmsh `list`, tmctl and tmstat have no revision, and the WAF service has its own. "If the revision changed between batches, read again" needs a probe. Bracket a read from several drivers with a REST generation probe before and after. Without REST, mark the view `MultiRevision`, and make `qualify` read the footprint again through one driver.

## 4. Transactions at every level

### T1. Write down the hierarchy

Seven nested levels are spread over four pages. One table would remove most of the confusion:

| Level | Scope | Atomic? | Commit point | Lives in |
|---|---|---|---|---|
| Native transaction | One device, one driver, one principal | Yes | `submit` / commit | Driver |
| Unit | Native transaction plus fence and receipt | Yes, fenced | Fence created | Adaptor |
| Virtual transaction | One device, all drivers and cycles | For traffic, at the switch | The switch unit | Adaptor |
| Estate transaction | One wave of devices | One outcome, not one instant | Decision record | Execution |
| Stage | One release stage: waves and gates | No | Gate | Orchestrator |
| Release | All stages | No | Final cutover | Orchestrator |
| Run | Release plus recovery | No | Ledger | Execution |

State which level each verb belongs to, and that a stage compiles to one estate transaction for each wave.

### T2. Fence lifetime and zombie sessions

"Remove a fence when … its baseline cannot be used again" is unsafe against a writer that is paused, not dead:

1. Worker A opens a tmsh `cli transaction` with the fence and the steps, and pauses before `submit`. A tmsh session has no idle limit like the 120 s of REST.
2. A's lease expires. Worker B makes a new attempt with the same fence and commits. Resolution succeeds, and `finish` deletes the fence.
3. A resumes and sends `submit`. The fence no longer exists, so A's transaction commits over B.

**Proposal.** Add an *attempt token*, which uses the token mechanism the design already has. Before an attempt, the coordinator creates `token-<attempt>`, and the attempt's transaction deletes it. When resolution ends, delete the tokens of every losing attempt *before* removing the fence. A zombie's transaction then fails on its missing token, whenever it arrives. Lab evidence already shows that a delete of something absent fails the whole transaction.

### T3. Locks and fences are configuration

Fences, `lock-*` and `held-*` data groups are ordinary objects. This has side effects the design does not mention:

- **Sync.** With automatic sync, each acquire, steal and release syncs the folder. With manual sync, members disagree on locks.
- **Saves.** A save, including the automatic save after a WAF change, writes them to `bigip.conf`.
- **Backups.** A UCS restore brings back stale locks and fences.
- **Drift.** They are excluded from drift and adoption, but other tools (AS3, GUI users) see them.

**Proposal.** Put them in a folder per partition (default `/<partition>/.bigip-control`, set by the authority setting) and decide the `device-group` of that folder deliberately. For a sync-group participant, keep them in the synced folder and resolve on the member that committed. For independent peers, use `device-group none`. Treat a restored lock with an expiry in the past as expired.

### T4. Verbs

`prepare` means four things:

| Where | What it does |
|---|---|
| `adaptor.prepare(draft)` | Pure. Makes a preview. |
| `Transactions::prepare(&ChangeSet)` | Pure. Divides into units. |
| `tx.prepare()` | **Writes to the device**: stages objects, applies copies, takes locks |
| Estate transaction | Phase 1 of two-phase commit |

adapter.md says "`prepare` never writes", which is false for `tx.prepare()`. Keep `prepare` for phase 1 (it has effects, as two-phase commit readers expect), and rename `adaptor.prepare` to `adaptor.preview` (the result is already a "change preview") and `Transactions::prepare` to `units`. Undo has five words: revert, restore, inverse, rollback and compensation. Use *revert* for a switch back, *restore* for the inverse of an in-place change, and *rollback* as the umbrella. `Transactions::release` collides with an application release; call it `finish`, as the switch figure already does.

### T5. External workflow engines

`tx.prepare()` returns an in-memory `prepared` that holds locks, staged names and receipts. Temporal, Argo, StackStorm or a CI job needs each phase as a separate, restartable activity. Give `Prepared` a stored form with a digest, like stored previews: `prepared.to_record()` and `adaptor.resume(record)`. Make `commit`, `resolve`, `finish`, `abort` and `revert` work from the record alone. This also makes "replace the orchestrator" real at the virtual-transaction level, not only at the ledger level.

### T6. Retries that are not safe as written

- **A `create` that is "already exists, equal" is treated as success** ([retry classes](../design/errors.md#retry-classes)). This would also adopt an object that another team created with the same content. The ledger would think this run created it, and retirement would delete it. Record it as `FoundExisting`, give it no inverse delete, and never apply the rule to fences, locks or tokens. For those, "already exists" means `LostRace`.
- **Queueing a step in a REST transaction is an exchange.** After `MaybeDelivered`, a second POST can queue the step twice. The REST submit already says "check the queue". Give it a retry class of its own, `queue`: read the queue, and send again only if the step is absent.
- **A deadline or cancel after a possibly delivered `once` exchange must be `InDoubtError`** with the deadline or cancel as its cause. It must not be `DeadlineError` or `CancelledError`. errors.md states this for cancellation ("before anything was sent") but not for deadlines.

## 5. Code layout

### L1. The figure is missing edges, and the CI check would enforce it

| Missing or contradicted | Evidence |
|---|---|
| Estate → model | "The estate uses the address and endpoint values of `bigip-object`." The figure has no arrow out of estate. |
| Execution → adaptor | The virtual transaction must record each attempt in the journal before the driver sends. If the journal is in execution, the adaptor needs it, which is a cycle. Define an `AttemptLog` port in the adaptor, which execution implements. |
| Orchestrator → adaptor interfaces | "It uses the adaptor through its interfaces." There is no arrow. |
| Drivers → catalogue | Error codes, retry classes and the options of each tmsh component all come from the catalogue. The catalogue is not in the figure. |
| Drivers → model, through the secret token | The secret token type moves to `bigip-object`, but "drivers do not depend on `bigip-object`", and drivers receive the token. Put `SecretToken` in `bigip-secrets` (or a small `bigip-secret-ref`), and re-export it from the model. |
| `Call`, `Problem`, `Delivery`, `RetryPolicy` | Every layer from the transport up uses them, and no package is named for them. Add `bigip-core` (std only) below the transports. |
| Secrets and profiler | "Not in the figure", but the CI check needs them. Draw them as leaf services with their allowed users. |

### L2. Names a reader would expect

- **The layer is "model", the package is `bigip-object`,** and `bigip-model` is the package being deleted. A reader will look for `bigip-model`. Either rename `bigip-object` to `bigip-model` after the deletion, or call the layer "object" everywhere (`bigip_control::object`, `bigip/object`). The first is better for readers, the second for history.
- **`profile` in `bigip_control::profile` is the profiler,** while `crates/bigip-control/src/profile` holds connection profiles, and BIG-IP has profile kinds. Name the module `profiler`.
- **`Appliance` and `adaptor.transaction(&device)`.** The adaptor is "for one device", but the example calls a method on an adaptor and passes the device. Use `appliance.transaction()`.
- **Codecs.** Every codec lives in `bigip-adaptor`, so the adaptor depends on every driver. Gate each codec behind a feature with the driver's name. This keeps the portability table true (an adaptor with only the archive source for WebAssembly).
- **The places that are not named:** the virtual transaction, locks, fences, the audit, the apply-cycle runner, `Access`/`Grants`, `FileTransfer`, the agent's file server for source URLs, and stored previews. Give each a module in the layout, for example `adaptor/{source, codec/*, transaction, apply, access, files, audit}`.
- **`journal` beside `execution`** reads as a peer layer. It is an implementation of `RunStore`. Call it `bigip-execution-journal`, or put it under `execution/journal`.
- **`api/adapter.md` and `workspace.md` are stale.** They describe `bigip-adapter`, `bigip-device`, `TmshTransport`, and `bigip-execution` "uses the validation in `bigip-model`". Bring them into line in the same change as the layout step, or they will mislead the first readers of the new code.

## 6. Each language

### Gaps across the pages

- **Swift is missing** from the [Bindings](../design/layers.md#bindings) table and from errors.md. estate-languages.md has it, and there is no `bindings/swift`. Kotlin is in the same position.
- **Top-level names differ.** Python is `bigip_control` in layers.md but `bigip.InDoubtError` in errors.md. Ruby is `Bigip::Adaptor` in layers.md and errors.md, but the code and estate-languages.md use `BigIP`. Fix one spelling per language now, before generators repeat the drift.

### Notes per language

| Language | Layers | Errors | Secrets and values |
|---|---|---|---|
| **Rust** | Good as designed. Choose the `Io` future, with a `blocking` module, not two traits. | The example does not compile: `e.problem().retry == Retry::AfterDelay(_)` needs `matches!`, and `return` sits in a `match` outside a function. Box `Problem` inside the variants (`Invalid(Box<Problem>)`) so the enum stays one pointer wide. | `Zeroizing`. Return `SecretValue` by move only. |
| **Swift** | One SwiftPM product, with modules per layer: `BigIPTransport`, `BigIPDriverTMSH`, `BigIPAdaptor`, `BigIPModel`, `BigIPEstate`. async/await, `AsyncSequence` for scans and pages, `Sendable` values, `Codable` for records, `Duration` and `Measurement` for units. A result builder for drafts as for the estate. In-process only: iOS forbids a subprocess bridge. | `enum BigIPError: Error` with one case per class and a `Problem` payload. `throws(BigIPError)` (Swift 6 typed throws) on public APIs. `CancellationError` maps to `Call` cancellation. `CustomNSError` gives a stable domain and code on Apple platforms. `InDoubt` and `Partial` are their own cases. | `SecretValue` as a `~Copyable` struct that clears in `deinit`. Swift is the one managed language that can forbid copies. |
| **C** | One header per layer (`bigip/adaptor.h`) and a prefix per layer (`bigip_adaptor_load`). errors.md uses `bigip_commit` with no layer, while the estate uses `bigip_estate_read`. Opaque handles with `_free`. `bigip_call` carries the deadline and a cancel flag that another thread can set. Each callback (resolver, user driver, estate function) takes `void *user_data`. Strings are UTF-8 with a length. | Fine as designed. Add `bigip_error_retry_after_ms`. | The resolver writes into a buffer that the *library* allocates, clears and frees, so the user never owns a copy. |
| **C++** | Namespaces per layer (`bigip::adaptor`), `<bigip/adaptor.hpp>`. `std::stop_token` for cancellation, `std::chrono` for deadlines, views as `std::ranges` ranges, `std::span` for bytes. | `std::out_of_range` (a `logic_error`, which means a programmer's bug) is wrong for a device object that is not found. Use `std::runtime_error` and keep `out_of_range` only for `at()`. `std::expected<T,E>::value()` throws `bad_expected_access<E>`, not the typed exception, so the two forms disagree. Ship `bigip::result<T>`, whose `value()` throws the typed error. Name the C++23 baseline. | A move-only `secret` that clears in its destructor. |
| **Go** | `bigip/adaptor`, `bigip/driver/tmsh`. The root `bigip` package with `Error` must import no subpackage, or there is a cycle. One `model` package with ~800 kinds plus WAF entities is a very large package. Generate one file per module, and consider `model/ltm` and others, with cross-module links through a generic `model.Ref[K]`. `iter.Seq2` for views and scans. | **A hazard:** `InDoubtError.Unwrap()` exposes the cause, so `errors.Is(err, bigip.ErrUnavailable)` is *true* for an in-doubt commit. Generic "retry on unavailable" code would then send a commit again. `InDoubtError` must not unwrap to a sentinel that can be retried. Give it `Cause()`, and let `Is` match only `ErrInDoubt`. Also, `errors.Is(err, ErrConflict)` must be true for a lost race. | `[]byte`, with `Destroy()`. Note that the garbage collector can copy. |
| **Tcl** | `::bigip::adaptor`, TclOO for appliances and transactions, `Tcl_ObjType` for values. Long calls (a WAF copy takes about 12 s) block the event loop. Offer `-command` callbacks and coroutine-aware forms. | `{BIGIP IN-DOUBT ...}` takes the place of the class, so `trap {BIGIP UNAVAILABLE}` does not catch an in-doubt error. That is correct: say so as a rule. Add `bigip::error field $options receipt`, so callers do not have to dig with `dict get [lindex ...]`. | The `Tcl_ObjType` rule "text holds the full value" must be **reversed** for secrets. The string form is a placeholder, and if Tcl drops the internal form the value is gone, which gives an error and not a leak. |
| **Python** | Sync and asyncio forms (`Appliance`, `AsyncAppliance`). Generated classes with `__slots__`, as the memory rule says. | The multiple inheritance from `OSError` subclasses works only because no class adds a layout. Add a test that guards this. `PartialError(ExceptionGroup)` cannot be empty, so a partial with no failures must not raise. | secrets.md lets a resolver return `bytes`, which is immutable and cannot be cleared. Prefer `bytearray` or `memoryview` and clear it after the write. |
| **Ruby** | `BigIP::Adaptor` (one spelling). `Data.define` for value records, `Enumerator::Lazy` for scans, release the GVL during calls. | `KeyError` for not found is right for mapping-style access only. For a device read, `StandardError` plus `BigIP::Error` is clearer. | `String#clear` does not wipe memory reliably. Clear the library's copy, and document the limit. |
| **TypeScript and Java** (not on your list) | | `InvalidError extends TypeError or RangeError`: one class cannot extend both. Make two concrete classes that share the brand. | |

## 7. Errors

- **`ConflictError` mixes two actions.** "The object exists" means plan again. "A lock is held" means wait. They have different `retry` advice under one class. Make `LockedError` a subtype, as `LostRaceError` already is.
- **`StaleError` and `PlanChanged`.** `qualify` refuses with `PlanChanged` (layers.md), but the class is `stale`. Use the code `bigip.plan.changed` in class `stale`, and drop the separate name.
- **`InDoubt` is called "a normal outcome, not an error" in layers.md,** while errors.md raises it from `commit`. Both are fine if stated: the internal `submit` returns `Outcome`, and the public `commit` maps it to `Result`. Also offer `commit_outcome()` for callers that drive recovery themselves.
- **`native.text` after a secret.** secrets.md drops the device text from every error on a connection that carried a secret. Say in errors.md that `native.text` is then absent, not redacted.
- **REST 400 is not always `invalid`.** The lab gave a 400 with a Java connection error for an unprovisioned ASM. Map it through the message ID or text to `unsupported` (module not provisioned) in the error part of the catalogue.

### E2. Role refusals are classified in the wrong layer

layers.md: "A syntax error for a command or field that the catalogue has on this build is a refusal by role. The driver gives `Denied { reason: NotInRole }`." This fails in two ways:

1. **Layering.** The driver would need the session's `Access` and grants, which are adaptor concepts. The rule for drivers says they know no model.
2. **Facts.** The lab shows that a module that is not provisioned gives the same text.

**Proposal.** The driver reports the native fact: `Syntax { token: "apm" }`. The adaptor reclassifies it, using the catalogue, the provisioning in `describe`, and the grants: `Unsupported(NotProvisioned)`, `Denied(Role)`, or `Invalid`.

## 8. The adaptor: one interface over all drivers

### A1. Secrets cut across transactions and transports

| Rule | Conflict |
|---|---|
| secrets.md: no token in a REST transaction, because the device keeps the values | A switch that changes a client SSL profile with a passphrase is a token in a transaction. "One transaction can rotate a TLS pair" (secrets.md) is the same thing. |
| secrets.md: the tmsh driver refuses secrets over REST | layers.md: "The tmsh and tmctl drivers do not know which transport they have." |
| WAF over shell sends its batch through `run util bash -c` | The system journal records command lines. A WAF request with a credential field would leak it. |
| "A write goes through these layers. No layer skips one." | `write_secret` is a separate write path, outside drafts and transactions. |

**Proposal.**

1. Give each transport a property `confidential_input`: true for SSH input, false for exec, shell over REST and WAF over shell. A step with a sealed value needs such a transport. The codec chooses the driver from this.
2. A switch that holds a sealed value goes through tmsh input over SSH, which keeps no transaction record. If the session has no such transport, stage a *new* profile or monitor (one request, outside a transaction) and switch the reference to it. This is the copy rule of P1 again, so it uses the same generation names.
3. Make `write_secret` a convenience over a draft edit with a token, so that it gets the preview, fence, audit and journal.

### A2. Mixing drivers in one switch

"The adaptor uses REST when it can carry every step, and tmsh when a step exists only in tmsh." If the switch has one step that only REST can carry and another that only tmsh can carry, no single native transaction holds both. State the rule: the switch is one native transaction, so it uses one driver. A step that driver cannot carry is staged (as a new object) or makes the guarantee `PerStep`, and the preview says which.

### A3. Driver credentials

The examples pass device passwords as plain arguments (`IControlRest(host, user, password, ...)`). The shared-session handle holds a token. Both are secrets. Use the same `SecretToken` and resolver path for the device login, and type the exported session handle as a secret value: cleared memory, no `Debug`, never serialised into a journal.

## 9. The estate

### S1. Three meanings of "role"

| Meaning | Page |
|---|---|
| A job that devices do (`role edge`) | estate-definition.md, planning.md |
| An account's permissions (manager, operator) | layers.md [Roles](../design/layers.md#roles) |
| Active or standby (the "role epoch") | planning.md, execution-contracts.md |

Keep *role* for the estate. Call the second *access role* (`AccessRole`, in `Access.roles`) and the third the *failover state*, with a *failover epoch*.

### S2. What the estate can express, and what it cannot yet

It covers device jobs well: tiers, HA, GTM and LTM on one device, MSP tenants, cloud, anycast, shared SNAT. These are still missing:

- **Sync domains on a group.** A device can be in a configuration device group, a GTM sync group, a WAF replication group and an APM policy-sync group. `group` has `-sync` and `-configures gtm`. Make it `-domain config|gtm|waf|access`, so that the WAF replication blocker (P4) and the access policy sync can be checked.
- **Principals.** "The estate contains no credentials", but the tenants section adds "the accounts of a tenant … as credential references with a principal". Both can be true: the estate names *principals* (no secret), and the `connect` lookup resolves a principal to a connection.
- **Access profiles in planning.** planning.md uses "access profile" for the ordered driver and transport choice for each operation. That collides with `apm/profile/access`, the most-discussed kind in layers.md. Rename it *connection plan* (or *route profile*), and let `connect` return it for each principal and operation.
- **Units.** estate-definition.md has *units* (a group, or a device without a group). layers.md has transaction `Unit`. Rename the transaction one to `CommitUnit`, or the estate one to `Target`.

## 10. External tools, scale, and replaceable parts

Strong already: replaceable stores, queues, workers, deployers, ownership and evidence providers. The planner's process extensions. Bundles for AS3 and Terraform. These points remain:

- **Horizontal scale is capped by the default conflict key.** planning.md: "a write excludes all other writes on the same authority" unless there is proof. A shared T1 pair or a GTM sync group with thousands of applications then serialises every change. Fences are that proof for an administrator, a manager or an iRule manager. Make object-level conflict keys the default where the unit is `AtomicFenced`, and authority-level only for `PerStep`.
- **Group commit for hot authorities.** Several deployments that change one GTM sync group in the same minute could share one estate transaction, with one switch and one sync. Each keeps its own fence records. Describe this as an option of the orchestrator.
- **Sharding.** State the shard key: the configuration authority, because conflict keys and fences are per authority. An estate transaction across shards needs its decision record in one store. Name that store.
- **Workflow engines.** See T5: a stored `Prepared` is what Temporal, Argo or a CI pipeline needs.
- **Terraform and cgo.** A Terraform provider in Go that needs the native library needs cgo for every platform in the registry build, which is a known pain point. An alternative to weigh in the open decision: compile the adaptor and the model to WebAssembly (WASI) and run it in pure Go under wazero. Go supplies the transports through the user-driver interface, which already exists. This keeps the provider pure Go.
- **Estate functions in other processes.** Estate functions run only in the program's language. Allow the planning process-extension envelope (JSON on stdin) for estate lookups too. A Go orchestrator could then use a Python team's estate without a saved snapshot.

## 11. Opinions: adaptor and estate versus applications

### O1. Opinions that leak into the adaptor

The adaptor should have no business rules, but it now invents device-visible facts:

| Opinion | Make it |
|---|---|
| Names of fences, locks, `held-*`, staged copies, uploaded files | One `InternalNames` setting for each authority, with defaults. Show it in the preview. naming.md's "no default convention" applies to application objects, not to these. |
| A source URL served by the agent is "the default" for file content | Many networks forbid egress from the management port. Make it one strategy, and choose it per authority from the estate (can the device reach the agent?). |
| `copy` as the default apply strategy | See P1: choose from catalogue facts, ranked. |
| Saving a partition only | Right for tenants. For an administrator principal, make it a setting. |
| `audit: on-recovery` | Good as a minimum. Keep it as the documented floor. |

### O2. The application layer needs a ready-made path

The application schema is very general: dimensions, slots, traits, mechanisms and packs. That suits brown-field work. But out of the box, a new user meets "no built-in default convention: validation fails" for names, and must choose a mechanism for any weighted control. Ship a **starter kit** as ordinary packs and templates, which a user can remove or override:

- A default naming policy: `/{owner}/{application}/{component}`, with `-{dimension}` suffixes and generation names.
- Composites: `http-service`, `https-service`, `tcp-service`, `waf-protected-https`, `access-protected-https`.
- Release strategies: blue/green with a pool selection, and canary with the iRule and data-group mechanism, with their role requirements so that the planner picks one that the principal can run.
- Ownership through the ledger (already the default), delivery mode read from the observed device group, and management `managed`.

Brown-field adoption is already well covered: recognition, `covers: listed`, borrowed objects, delegated deployers, AS3 tenants. The one conflict is P1: the first change to an adopted WAF or access policy must not rename it.

## 12. One vocabulary

| Word | Meanings now | Proposal |
|---|---|---|
| binding | language package; `ResourceBinding` (adapter.md); planning `Binding` record; estate unit "is a binding"; name binding | *binding* = language package; `DriverBinding`; `TargetBinding`; keep *name binding* |
| role | estate job; account permissions; HA state | role; access role; failover state |
| unit | estate unit; transaction `Unit` | target; `CommitUnit` |
| prepare | preview; split into units; phase 1 with effects | `preview`; `units`; `prepare` |
| activation | traffic exposure; apply state; copy or in-place | activation; `ApplyState`; apply strategy |
| access profile | APM kind; driver selection | APM only; *connection plan* |
| profile | BIG-IP kinds; connection profile; profiler | kinds; `ConnectionProfile`; `profiler` |
| stage | release stage; staging by digest; WAF staging; `Transactions::stage` | stage (release); *stage* in a transaction only as "staged object"; WAF *staging* as the device calls it |
| release | application release; `Transactions::release` | release; `finish` |
| grant | `Access.grants`; ownership grants; lease `Grant`; `CredentialGrant` | `Permissions`; claim scope; `Lease`; `CredentialGrant` |
| pending | `Activation.pending`; "known after apply" | `unapplied`; `Pending` |
| view | object-model `View`; common views (`rule-set`); "a view of the same object" | `View`; *projection* for common views; *alias kind* |
| transport / carrier | packages and interfaces; "carrier" in files and WAF | transport everywhere; drop *carrier* |
| adaptor / adapter | layer; `bigip-adapter`; `ResourceAdapter` (planning); queue "adaptors" (execution) | adaptor = the layer only; `ResourceSemantics`; queue *connector* |
| revision / generation / version / epoch / incarnation | all used for change counters | revision (ours), generation (device field), version (schema and packs), epoch (leases and failover), incarnation (process) |
| check / qualify / validate | three verbs for "is this allowed now" | `validate` (pure, schema), `qualify` (I/O, device), drop `check` for `executor.qualify` |

## 13. Document fixes, smaller

- errors.md, Rust example: see §6.
- layers.md, [Each kind in the switch](../design/layers.md#each-kind-in-the-switch): LTM policy row, following the lab results.
- layers.md: the [Facts from the lab](../design/layers.md#facts-from-the-lab) table says "LTM policy | publish" as apply. Add "publish can be in the switch".
- layers.md, step 12 appears twice: "12. Across drivers" after 12a–12f. Number it 12g.
- application-schema.md, "Policy apply": "On BIG-IP 21.1, a WAF change with a transaction ID takes effect immediately" agrees with the lab. "Never put a WAF change in a step that promises to commit or fail as one unit" is now too strong: the bulk task is a unit for one policy. Point to the bulk task.
- adapter.md: `bigip-adapter`, `bigip-device`, `TmshTransport`, `bigip-model` (see L2).
- The spelling decision (`adaptor`) is open in layers.md but the pages already use it. Close it, and rename `api/adapter.md`.

## Order of work: what to settle before step 1 (layout)

Step 1 moves code only, so these must be decided before it, or they will be moved twice:

1. Where `Call`, `Problem`, the codes and `Delivery` live (`bigip-core`).
2. The model package name (`bigip-object` or `bigip-model`).
3. Where the secret token type lives.
4. The `AttemptLog` port between the adaptor and execution.
5. The vocabulary table above, at least for the type names that step 1 creates: `TmshCarrier` or a transport name, `Unit`, `Access`, `Grants`.

Everything else in this review can follow the existing order of the work.
