# Language implementations and conformance

[Design index](README.md) · [Customer interfaces](provider-api.md) · [Provider catalogue](library.md)

Each binding exposes the [direct and controlled drivers](implementation/driver.md), scoped reports and the [CARS consistency result](cars.md#evidence-contract). Qualify provider authoring with the [independent language tests](implementation/extensions.md#binding-delivery).

## An integration from scratch in any binding

**A customer must be able to write a complete integration in any [binding language](../../../bindings/README.md).** They can start with an empty package, the installed binding and their choice of client. Their code can own authentication, selection, pagination, mapping, coverage, submission, inspection, renewal and retirement. This applies to every provider family, including IPAM, ID issuance, DNS, CA orders, key custody and secrets. A non-Rust author needs no custom Rust code, SDK fork, private wire knowledge, vendor-specific SDK feature or mandatory forwarding service.

The proposed distribution ships a common Rust implementation of each stock provider. Expose it as an optional convenience through the bindings. Keep the provider independent of the planner and make the stock implementation removable. A language can also ship an independently maintained alternative. Every binding ships editable examples and a test kit for writing a provider from scratch. A binding that can only configure a stock client, submit a static snapshot or override a selector fails this requirement.

| Layer | Responsibility | Replacement test |
|---|---|---|
| SDK core and binding | Domain records, type checks, authority and budget enforcement, canonical digests, plan and recovery semantics | Change the provider without rebuilding the SDK or losing proof checks |
| Stock provider | Optional vendor client, authenticated calls, paging, normalisation and domain outcomes | Disable the entire provider module. Re-run the equivalent contract using a customer implementation |
| Customer package | Implement any supported operation or a complete provider with its own clients, types, settings and code | Start with the public binding and fixtures. No stock provider import, subclass, generated vendor client or linkage to a vendor implementation |
| Host | Register provider instances, issue scoped grants, persist checkpoints, select execution routes and decide when to run | Restart with fresh handler instances and resolve outstanding operations by persisted identity |

The shared core may still be linked by the binding. No request should have to pass through the stock implementation to reach the customer provider. The SDK supplies a validated call, never a prebuilt vendor-specific request the provider must forward. A direct invocation of a provider does not bypass grants or permits for effects. Installing a module starts no watcher, refresh task or global credential discovery.

## Registration and invocation

1. **Describe.** Obtain the public schema for a standard family or register a [new namespaced contract](interfaces.md#adding-an-operation) with typed inputs, outputs, selector variants, sensitivity and fixtures. Every binding must support user-defined schemas through public type builders or a checked dynamic value API. No change to a Rust enum or recompilation of the host is required to add an application-level family. Device writers still require a qualified pack.
2. **Implement.** Provide a `Rule`, `Read`, `Hold` or `Change` in the chosen language. Provide inspection and lifecycle callbacks for the advertised effect profiles. Declare supported methods, coverage, concurrency, time limits and authorisation requirements. A language-native client owns credentials and protected material within the appropriate worker boundary. Return typed values and opaque references. The SDK builds the envelopes.
3. **Register.** Bind the handlers, descriptor, implementation identity and immutable configuration digest to a scoped registration handle. Validate exact schema and qualification. Resolve the estate's purpose to a provider, authority, incarnation, route and permitted call set. Persist those identities with the plan. Process pointers, closures, runtime objects and credentials remain outside it.
4. **Invoke.** Either call the handler through the language runtime or let the host take a typed question or permitted work item and submit a correlated result. Both paths use identical validation. The latter accommodates event loops, isolated interpreters and hosted workers. The host can run the provider entirely in the binding language. There is no requirement to speak a separate broker protocol.
5. **Return.** Translate exceptions or rejected promises to redacted typed problems. Preserve item-specific failure in a batch. Once dispatch may have occurred, cancellation, an interpreter exit or an exception can leave the outcome unknown. Only an attributed receipt or inspection settles that uncertainty. Reject uncorrelated results.
6. **Restart.** Re-register a fresh implementation against the same pinned source, binding and operation scope, then inspect the persisted operation. Never serialise a callback. Resolve outstanding effects before retiring the inspection route. Revoking a registration prevents new work. It does not erase existing obligations or authorise fallback to the stock provider.

### Worked customer implementation

A team uses its own IPAM service with permanent allocation and a customer-specific approval endpoint. Start with the installed Python binding and an HTTP client. The same exercise is required in every language. No stock IPAM client is installed.

| Call into the team's implementation | What its code supplies | SDK or host responsibility |
|---|---|---|
| `Read` on `capacity.lookup` | Query by issuer, owner and slot or a durable record. Return a scoped proof, ambiguity or partial visibility | Check the physical space, generation, tenant and deployment ledger |
| `Read` on `capacity.availability` | Request eligible ranges, observed occupancy and snapshot revision | Explain the candidate set. Treat reads as advisory |
| `Rule` on `corp.example/address-policy@1` | Approve a subset of purposes and ranges from supplied, pinned policy facts | Reject wider scope. Obtain the actual external approval through a declared effect if needed |
| `Hold.ensure` | Consume the admitted operation and exact slot, send the service's allocation request with correlation, return its durable record or a pending result | Record intent and permit before the call. Verify the record and atomically link the slot. No separate commit method |
| `Hold.inspect` | After a simulated lost response, query the original operation using the team's API and return its owner, source revision, address and proof | Keep exclusion until attributed. A later plan reuses the same record even with zero free capacity |
| `Change.apply` and inspection | Conditionally link the accepted address to a CMDB service entry at the expected revision. Reopen by operation ID | Treat projection as a separate effect with its own grant and receipt. Failure cannot fabricate release of the IP |
| `Hold.release` | Check expected record, owner and generation and request retirement only with approved proof | Require withdrawal, drain, retention expiry and an empty reference set. Verify retirement independently |

For an issuer integration, substitute the subject and key handles for the address specification. Implement order creation, order inspection, challenge progress, finalisation and retirement policy in the binding. Use an independently authorised DNS provider for validation. A lost finalisation reply must be inspectable without ordering another certificate. A customer-defined key or secret worker may perform protected operations without exposing key bytes to the planner. Registration must express those capabilities without requiring a stock ACME, DNS or secrets module.

## Minimum public surface

### First qualification milestone

Start with contract, substitution and replay parity in the bindings. For a first reference host, qualify a small Rust path for supplied inventory, named associations, pinned shared content, address inspection and one membership source. Run a second, independent reader in Python behind the same binding contract. Give it identical visibility and fixture inputs. Check equal domain results and exclusions with distinct implementation provenance. Reopen an interrupted Rust-originated reservation from a Python host using the original journal key and the selected authority's qualified inspector. Require zero duplicate sends. Reverse the language direction with the same wire fixtures.

Repeat with the entire stock integration disabled. Register a customer-only directory type, implement the IPAM exercise and process the replay with no stock call. Expand by binding against the same published conformance corpus. The Rust and Python pilot cannot establish any other binding's support. Regenerate trial APIs and fixtures together when a schema changes.

### Required operations

| Capability | Each language exposes |
|---|---|
| Use | Use a stock provider through typed settings, or construct a customer provider with its own client. Call a supported operation directly |
| Replace | Implement an entire integration locally or replace a single operation. No stock vendor code is required. Preserve authority and inspection when changing routes |
| Extend | Declare and validate a custom type, register a handler and bind its result into a declared consumer field |
| Compose | Build definitions and typed expressions, configure a purpose map, pin versions and inspect the effective assignment |
| Drive | Supply one question or a bounded batch, preserve continuations, submit answers and handle cancellation |
| Inspect | Access typed coverage, redacted problems, authority and revision evidence, issued IDs and pending effects |
| Recover | Reopen by stable identity, inspect possible effects and supply a correlated answer after process restart |
| Test | Run the same stock and user-handler fixtures using a language-native test client, without live credentials |

A language exposes operation-specific methods and native data types. Wire encoding is an interchange detail. Callback registration returns a scoped handle. Removing it prevents new work without forgetting submitted operations. Providers receive immutable request data. Declare thread safety, client ownership, maximum concurrency, reentrancy, async behaviour and cancellation. A host must be able to dispatch questions outside a planner lock. Do not retain borrowed memory past its lifetime. A worker can report a result after the local client has cancelled.

## Per-language delivery

Each row describes a customer implementation built from scratch using the public binding. Apply the full common test suite plus the runtime-specific test. These are proposed requirements.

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

WebAssembly is a deployment target. Browser examples must make their own portable selection and mapping behaviour inspectable. A customer can implement the trusted worker in any capable binding using the same operations and correlation records. A trusted host owns private network reachability, durable authority, protected credentials and privileged operations where the environment requires it. Count a host-backed operation separately from an independent browser implementation. Missing safe support remains an explicit gap. The browser design does not confer direct device write access.

## What every stock provider ships with

1. A human description, operation type IDs, settings and selector schemas, supported source versions, required permissions, capability and consistency claims.
2. One reusable reference implementation, optional dependencies, installation instructions and a minimal invocation from each supported binding.
3. Operation-specific input and output examples for the binding test kit. Include one example using direct input instead of the provider.
4. Redacted request and response fixtures covering success, absence, empty, denial, incomplete visibility, stale facts, throttle, cancellation and deadline.
5. For writes, an exact list of side effects, prerequisites, correlation limits, inspection and conditional compensation. Include a lost-reply and restart transcript. Document the least guarantee needed to enable the capability.
6. A second example binding the same interface from a workload and a shared or onboarding assignment where meaningful. The large enterprise recipe stays in the examples collection.

## What every binding ships with

- A complete, editable service-directory reader built in that language, with pagination, scope checking, omissions and deadlines. Include the same successful and incomplete responses as the [worked example](provider-api.md#one-reader-in-two-bindings).
- An editable synthetic authority exercising ensure, inspect, optional commit, renewal, retirement and a conditional update. Demonstrate a pure rule and registration of a custom selector and family. Show both normal use and restart after a lost reply.
- A public fixture runner, typed builders for all operation records and a stock-disabled test configuration. Exercise each applicable family with customer-owned handlers, including privileged operations through a suitably scoped worker. Include one example of a shared or onboarding assignment as well as a workload.
- A capability report distinguishing stock invocation, implementation from scratch, permitted execution environment and live qualification. Report unsupported combinations explicitly.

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

Run an installed-package test matrix with three independent axes. Test the stock implementation against its vendor fixtures and qualified environments. Test the public binding against every shape, lifecycle and family using locally written handlers with the stock route unavailable. Test each exposed stock invocation through the binding for correct value, scope, error and cancellation handling. Record the operation, implementation, binding, environment and evidence level separately. A passing stock client or a successful cross-language replay cannot establish the ability to write a provider from scratch. Report missing cases per language.
