# Rust API parity for every binding

This plan follows the [rearchitecture plan](../plan.md) and the [SDK layer map](layers.md#layers). The baseline is the public Rust SDK at `0829783d`. Reconcile the inventory with current main and the exact sibling revisions before implementation. This plan does not release a paused chunk or approve live lab work.

## What parity means

Every supported operation in the public Rust SDK has a documented entry point in each native SDK. The language can use its own types and call style. Given the same inputs, feature set and evidence, it must report the same result or refusal and preserve the same ownership, delivery, cancellation and recovery guarantees. Include optional Rust features, public extension points and supported data formats. A generated type, a JSON parser or an example that only creates a draft does not prove that the corresponding workflow runs.

Include configuration parsing and rendering where Rust makes these available through a public SDK or supported sibling package. Record which package owns each contract. For each Rust trait or extension point, provide a language-native callback or a supported interface with equivalent capabilities. Keep private helpers and private state layouts out of the contract.

Browser WebAssembly must cover every portable operation. For live operations that need SSH, protected files, a durable process or a privileged device session, define a typed client and a separately deployed trusted host. The host runs the same checked SDK and owns credentials, journals and device connections. Count those capabilities as **host-backed**. Count unsupported capabilities as open until a tested path exists or the owner approves a narrower browser scope. The native SDKs link in process. The Bash, Fish and Zsh integrations use the separately installed `f5ctl` command from `f5-cli`.

## Work and dependencies

Owners below are proposed roles. The steward assigns people and exact bases on the whiteboard. Language work can proceed in parallel when the relevant contract and shared implementation are ready.

| Phase | Proposed owner | Work | Exit evidence |
|---|---|---|---|
| 0. Inventory | SDK integration and language maintainers | Extend the existing coverage inventory and checker. Add first-class Swift and Kotlin entries. Enumerate public Rust operations, types, feature combinations and extension points. Map each operation to its layer, public entry point and platform requirements. Record current evidence, gaps and dependencies by language. | Reviewed baseline with a stable ID for every contract. Separate counts for public API, installed fixture proof, connected qualification and published docs. Every gap has an owner. |
| 1. Shared native contract | Rust core, C ABI and binding infrastructure maintainers | Expose missing operations once through the shared Rust implementation. Use typed C ABI handles where applicable and reuse the shared protocol or native wrapper where it already preserves the contract. Define ownership, bounded streams, callbacks, error data, timeouts, cancellation, version negotiation and feature discovery. | Shared conformance cases pass at the native boundary. ABI mismatch and unavailable features give a typed error before device I/O. |
| 2. Device stack | Transport, driver, model and language maintainers | Close gaps in transport, driver routing and composition, archive input, configuration parsing and rendering, typed models, adaptor reads and single-device planning. Expose one composed driver per authority, with rule selection and caching in the driver tree. Add the supported Bash carrier, tmsh over Bash and other explicit Rust routes. | From each installed package, load the same archive, resolve the same object links, exercise a connected read, verify cache and route selection, and compare the same draft preview and inverse. |
| 3. Execution | Execution and journal maintainers with language maintainers | Expose admission, prepare, submit, wait, stop, recovery, checked inverse, audit receipts, credentials and secret providers, and store and worker extension points. Preserve the distinction between caller cancellation and device state. | Fault cases prove equal semantics across bindings, including lost replies, process restart, competing writers, refusal before send and no redispatch after possible delivery. |
| 4. Applications and estates | Application and estate maintainers with language maintainers | Expose application documents, native object placement, rollout plans, estate definitions, connected previews, durable stages, ConfigSync and DNS traffic actions, recovery and grouped inverse. Give Swift and Kotlin public native APIs for release planning and estates. Extend Go beyond its native-workload stage. Lift languages that stop at fixture rehearsal onto the checked estate path. | One installed example per language runs a staged GTM and HA LTM deployment and recovery against the shared fixture. Connected qualification carries its own evidence. |
| 5. Workload engines and onboarding | Engine and device baseline maintainers | Expose the Rust workflows for native, built-in Declarative API, iApp, iApps LX, AS3 and FAST, including retirement where Rust supports it. Expose device readiness, native baseline and provisioning, and Declarative Onboarding preview, deployment and task observation. Carry ownership and exact-build requirements through each surface. | Per-engine examples prove the accepted lifecycle, unsupported-build refusal, ownership checks and the relevant rollback or recovery result. Parsing and readback have separate proofs. |
| 6. Operational facets | Adaptor and diagnostics maintainers | Close gaps in the public Rust facets, including files and artefacts, TLS, variables, statistics, workload status and profiling. As diagnostics enter the public Rust API, inventory flows, persistence, health, logs, probes, PCAP and RRD through the same gate. | Fixtures cover data types, filters, bounded transfer, partial reads, capability and role refusals, ownership, cancellation and portable formats. Connected evidence states the build, role and carrier. |
| 7. Manuals, packaging and release | Language documentation and release maintainers | Publish each language in its native documentation system. Reuse shared explanations, diagrams and fixtures. Compile examples as consumers of installed packages. Publish native packages, manuals and the coverage matrix from the same source revision. | Clean install on every supported platform and runtime. All required examples and parity checks pass. Verify the published packages, docs and coverage matrix at the exact release revision. |

Phase 0 must settle operation identities and terminology before the matrix becomes a release gate. Phase 1 can deliver small contracts in order of need. Keep documentation and installed examples with each implementation phase. Start the Swift and Kotlin release-plan and estate-preview work as soon as the read contracts are ready. Carry durable stage execution through Phase 3 before exposing it as supported. Give C++ a public wrapper over the C facade, and Kotlin a public Kotlin interface over JNI-backed services. JavaScript and TypeScript share the Node add-on and have separate installed consumer proofs.

## One inventory and one conformance suite

Extend [the coverage registry](../../bindings/coverage.toml) and [its checker](../../tools/binding_coverage.py). Use the Rust public exports, including feature-gated exports, to detect additions. Review operation IDs at the semantic boundary so a changed method name does not orphan its evidence. Generate the published coverage table from the registry.

Record the following for each operation and language:

- Architecture layer, public Rust symbol and feature, native entry point, supported runtimes, and owner.
- Public API status, installed fixture result, connected qualification status, manual link and last verified revision.
- Applicable constraints for appliance build, module, account role, carrier, platform and data format.
- Named evidence for success and refusal. Record capability gaps and platform limits as open or owner-approved, with an issue and review date.

Run shared input vectors through the installed entry points. Compare typed results, error codes, outcomes, observations and receipts. Check dispatch counts as well as result values. Include boundary values for counters and payload sizes, absent versus unread fields, callback lifetime, dropped handles, cancellation and deadlines. Test public sync and async forms wherever a binding offers both. Test independent process restart for durable state. Retain the native test layer for language-specific ownership, resource lifetime and concurrency rules.

Keep fixture evidence separate from connected qualification. A qualified Rust carrier or appliance capability can support multiple bindings that use the same path. Each binding still needs its own installed proof that it selects that path and preserves the same constraints. Use connected tests when a binding introduces a different carrier, credential path, process boundary, role or observable behaviour.

### Import qualification receipts

Record each reviewed proof in a JSON receipt with `version` set to `1`, the
full SHA-256 source `revision`, and a `proof` array. Each proof names the
`contract`, `language`, `kind`, `subject`, and `scope`. Use the fixture path
for `installed`, the native symbol for `connected`, and the rendered manual
path and anchor for `published_docs`. Include the relative `artifact` path
and its lowercase `sha256`. Record the platform, runtime, appliance or site
scope as applicable. Keep the receipt and artifacts together.

```sh
python3 tools/binding_coverage.py --parity-source \
  --parity-revision "$revision" --parity-evidence "$receipt" --out parity.json
```

Repeat `--parity-evidence` to combine receipts for the same source revision.
The report checks the named public entry point and artifact digest, and keeps
individual scopes separate. Each evidence kind counts once per contract and
language even when multiple runtimes have evidence. Review the underlying
artifact for each claim before recording it.

## Scenarios every manual must run

1. **One HTTPS virtual server.** Use the adaptor to create a pool, install and attach TLS assets, create the virtual server, verify a request, change the configuration and remove the owned objects. Show an error and its recovery path.
2. **An application across GTM and an HA LTM pair.** Define the application and estate, preview placement, apply a stage, verify peer readiness and DNS traffic, then recover or run a checked inverse after a controlled failure.
3. **Onboarding.** Read the initial device state, preview a native baseline and a DO change, apply an approved change and verify readiness or task outcome. Mark each version, role and feature constraint.
4. **Operations and recovery.** Follow a typed object from an archive or connected view to statistics and diagnostic data. Use the same error matrix to show timeout, refusal, uncertain delivery and durable recovery.

Use the [shared estate fixtures](../../fixtures/estate/checkout-estate.json) and [two-site release document](../../fixtures/estate/checkout-two-site-release.json) where appropriate. Each native manual links to the API, architecture, design and glossary. Give examples and diagrams stable fragment links. Use light and dark themes. Publish syntax-highlighted SCF and verified web UI and client screenshots when the connected run qualifies. Label fixture output as fixture output.

## Release gate

Before calling a binding complete, every applicable contract must have a public entry point, passing installed evidence and published documentation. Every connected claim must have attributable qualification for its scope. The parity report must show zero unassigned gaps, zero undocumented supported operations and zero missing required proofs. Report approved platform limits and host-backed coverage explicitly. New public Rust operations must update the inventory and their binding coverage in the same change, or carry an explicit owner-approved staging decision that remains visible in the report.

Use the [binding workflow](../../.github/workflows/bindings.yml) for installed conformance and the [package and manual workflow](../../.github/workflows/packages.yml) for release evidence. Reuse native build outputs across language jobs and use verified published tools for documentation dependencies. The steward verifies the released files and live manual links against the exact source revision. Completion of this plan does not change the separate Chunk 10 release criteria.
