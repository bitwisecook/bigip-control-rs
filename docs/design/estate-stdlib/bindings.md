# Language implementations and conformance

[Design index](README.md) · [Customer interfaces](provider-api.md) · [Provider catalogue](library.md)

## Independence is a delivery requirement

Each [binding language](../../../bindings/README.md) gets independent, usable implementations of the common stock providers in that language, with editable source and working examples. A customer can use a provider directly, substitute one of its functions or register it with the planner. A wrapper that calls another language's implementation of the provider does not meet that requirement.

Keep the planner, validated records, execution rules, schemas and behavioural tests common. Continue to share the SDK's existing device and planning machinery under the [binding parity design](../binding-parity.md). This proposal adds a distinct obligation for provider logic. Sharing an industry-standard HTTP, DNS, authentication or vendor library is compatible with it. An implementation owns how it constructs a query, checks the response and scope, handles paging and failures, normalises values and maps recoverable effects.

A reader should be independently useful with an injected client, call and typed question. The effect path additionally needs admitted work, inspection correlation and the relevant grant. Installing a stock module must never start a polling loop or register global credentials.

## Minimum public surface

### First qualification milestone

Start with contract, substitution and replay parity in the bindings. For a first reference host, qualify a small Rust path for supplied inventory, named associations, pinned shared content, address inspection and one membership source. Run a second, independent reader in Python behind the same binding contract. Give it identical visibility and fixture inputs. Check equal domain results and exclusions with distinct implementation provenance. Reopen an interrupted Rust-originated reservation from a Python host using the original journal key and a compatible inspector. Require zero duplicate sends. Reverse the language direction with the same wire fixtures.

This pilot measures cost and proves portability. The delivery goal remains independent stock provider implementations in each binding language. Expand by operation with explicit maintainers and conformance evidence. Label a language that can replay a receipt separately from one with a qualified native provider. A hosted client counts only for the capability it actually implements.

### Required operations

| Capability | Each language exposes |
|---|---|
| Use | Construct one stock provider with typed settings and an injected client or approved client factory. Call a supported operation directly |
| Replace | Register a local handler for a standard operation and selector type. Replace a route in an estate without editing a workload |
| Extend | Declare and validate a custom type, register a handler and bind its result into a declared consumer field |
| Compose | Build definitions and typed expressions, configure a purpose map, pin versions and inspect the effective assignment |
| Drive | Supply one question or a bounded batch, preserve continuations, submit answers and handle cancellation |
| Inspect | Access typed coverage, redacted problems, authority and revision evidence, issued IDs and pending effects |
| Recover | Reopen by stable identity, inspect possible effects and supply a correlated answer after process restart |
| Test | Run the same stock and user-handler fixtures using a language-native test client, without live credentials |

A language exposes operation-specific methods and native data types. Wire encoding is an interchange detail. Callback registration returns a scoped handle. Removing it prevents new work without forgetting submitted operations. Providers receive immutable request data. Declare thread safety, client ownership, maximum concurrency, reentrancy, async behaviour and cancellation. A host must be able to dispatch questions outside a planner lock. Do not retain borrowed memory past its lifetime. A worker can report a result after the local client has cancelled.

## Per-language delivery

These are proposed packaging shapes and acceptance criteria. The initial Rust and Python design examples establish terminology. They carry no exclusive implementation status.

| Language or runtime | Usable implementation shape | Particular test |
|---|---|---|
| Rust | Optional modules with owned request and result records, traits and injected clients | Run with a selected provider feature and no unrelated vendor clients |
| Python | Importable Python modules with typed records, protocols and native sync or async clients | Replace one reader with a Python function, test cancellation and interpreter restart |
| Go | Packages with small interfaces and context-aware functions | Cancel a paged request and preserve partial coverage |
| C | Source modules with typed structs, explicit lifetime and error rules, function tables and caller context | Drop a registration while a request is outstanding without losing its result |
| C++ | Independent C++ providers with owned value types, callable policies and RAII resources | Exercise provider logic independently of any C provider implementation |
| Tcl | Packages with namespace commands, typed adapters, command prefixes and explicit interpreter lifetime | Reopen from saved questions in a new interpreter without evaluating data as code |
| Ruby | Modules with ordinary objects and callable implementations | Preserve exception classification, terminal receipts and redaction |
| Java | Java providers with typed interfaces, values and asynchronous results where appropriate | Replace a provider through a Java registration and reopen an effect after JVM restart |
| Kotlin | Kotlin providers with typed functions, sealed outcomes and coroutine cancellation | Show that a cancelled awaiting coroutine cannot lose a submitted effect |
| JavaScript | Maintained JavaScript source with explicit module exports, promises and cancellation signals | Distinguish a missing field, null and unknown, and retain opaque IDs |
| TypeScript | Independently maintained typed provider source with discriminated outcomes | Compile and run a TypeScript provider, beyond declarations over a JavaScript implementation |
| Swift | Swift modules with protocols, typed results and explicit isolation | Test task cancellation and sendable provider state |
| Browser WebAssembly | Browser-local portable provider logic, supplied snapshots, scoped fetch where permitted and a typed trusted-host path | Run portable cases offline, label host-backed privileged calls and prove sensitive material stays outside the page |

WebAssembly is a deployment target. Browser examples must make their own portable selection and mapping behaviour inspectable. A trusted host owns private network reachability, durable authority, protected credentials and privileged operations where the environment requires it. Count a host-backed operation separately from an independent browser implementation. Missing safe support remains an explicit gap. The browser design does not confer direct device write access.

## What every stock provider ships with

1. A human description, operation type IDs, settings and selector schemas, supported source versions, required permissions, capability and consistency claims.
2. An independently usable implementation, optional dependencies, installation instructions and minimal working configuration for that language.
3. An editable “replace this function” example using ordinary host-language code. Include one example using direct input instead of the provider.
4. Redacted request and response fixtures covering success, absence, empty, denial, incomplete visibility, stale facts, throttle, cancellation and deadline.
5. For writes, an exact list of side effects, prerequisites, correlation limits, inspection and conditional compensation. Include a lost-reply and restart transcript. Document the least guarantee needed to enable the capability.
6. A second example binding the same interface from a workload and a shared or onboarding assignment where meaningful. The large enterprise recipe stays in the examples collection.

## Shared conformance cases

Each case declares the operation and schema version, caller scope, supplied clock, initial state, synthetic vendor responses, allowed calls, expected typed results and evidence, final state and forbidden calls. The comparison normalises only expressly irrelevant fields. Compare canonical payloads separately from implementation-specific identity, timing and transport metadata. Two different implementations need not have the same implementation digest.

| Case | Expected outcome |
|---|---|
| Reader plugged into another root | Same scope and arguments produce the same domain answer. A different principal requires a new access check |
| Empty page with continuation | Continue reading. No premature empty-set result |
| Last page denied | Partial or failed outcome. Zero membership removals |
| Duplicate service name in different sites | Scope selects one or reports ambiguity. Never take the first arrival |
| IPv6, non-default routing space and reused address | Typed socket identity survives encoding and does not collapse across spaces |
| Unchanged EC2 set in another order | Same canonical members and zero device changes |
| Unsupported guarantee or schema | Typed refusal before a mutating call |
| Last IP and two competing requests | At most one durable occupant of the physical conflict key |
| Reopen a possible effect | Inspect original operation. Zero blind resubmissions |
| Different source credentials | No cache reuse across disjoint views and no credentials in diagnostics |
| Half-published capture or stale generation | No visible partial commit. Point lookup, listing and coverage agree under one authorised pin |
| Older parent profile and newer vendor bundle | Show separate observed and reference values. No automatic ownership or upgrade |
| Identical listener selection with a different served leaf | Configuration proof stays separate from service proof. Block retirement of the previous identity |
| Host termination after a successful read | No background thread, timer, service or later provider call |
| Portability | Read a saved authorised answer produced by another language and replay the decision without its interpreter |

Use ordinary installed-package examples for each language. Record evidence per provider × operation × language × environment. Separate fixture results from live read, write and recovery qualification. Do not infer native-provider correctness from a shared SDK test. A complete complex recipe in one language is useful design evidence but does not close support for the stock interfaces in the others.
