# Database variables (BigDB)

[Plan](../plan.md#acceptance-and-release) · [Layers](layers.md) · [Object model](object-model.md) · [Adaptor](api/adapter.md) · [Secrets](secrets.md)

Status: proposed for steward review. Chunk 17, Release-002, control base
`04446decb55a0b3de57efdea3a4eb7bb062335a086fe9b6a957d4c9de63ce552`.
Revision 2, following steward review of
`cb827fd6f4608c5ee36b795ae161f8364bae6b0359b777cbc5571dfde6c0a31e`.
This page authorises no implementation, capability record or live test.

## What the library has

`sys/db` is an object kind with a bare lower-case SDK key, outside all
partitions. That key is not a promise that every native spelling is lower
case. The current planner and public key constructor refuse a mixed-case
key, and the archive parser folds section headings to lower case.
[The catalogue](../../catalogue/variables.toml) defines its fields, but does not
list each variable. The device makes and removes the variables. Only their
`value` field can change. The fence for a variable is in `Common`; this does
not put the variable in that partition, or make its value shared by the pair.

The shared object model has `ValueRange`, `VariableValue` and `Fit`. The
[adaptor](../../crates/adaptor/src/variable.rs) interprets the value and the
default with the range from the observation. The [archive decoder](../../crates/adaptor/src/codec/variables.rs)
reads the active file and the comments in the defaults file. The
[planner](../../crates/planner/src/variables.rs) checks the value, protects the
range and default, refuses create and delete, and implements a clear as a set
to the observed default. A file read for the descriptions exists, separate
from the ordinary value read. These are the starting contracts, not new APIs
to replace. The [variable fixtures](../../crates/adaptor/tests/variables.rs)
exercise REST, tmsh and archives, including a partial archive, a secret and
range/default drift; the [six-variable archive](../../fixtures/variables/README.md)
has synthetic cases for the native bindings.

The pinned dependencies at this base are `bigip-connections-v1.3`
(`b4c1e34eb4df44e639d97070c4538a6cb7e2baa4f7d6027e1fb401fa881f39f2`)
and `bigip-shared-object-v9`
(`aaf98a535470c36b57d14c4b006c15e092d89f5dc73c91396b5e4010857d0e48`).

[The 24 December lab observations](../lab-results/2026-12-23.md) are raw
information at BIG-IP 21.1.0.4, not SDK qualification for this change:

- The live list has 2,626 variables and `BigDB.dat` has 2,510. The SCF has
  11 variables, the non-default ones eligible for SCF. The UCS has the active
  file; QKView has active/default files and running state. An ordinary permitted
  read does not require the administrator shell used for the defaults file.
- Native tmsh reset works. The three attempted REST `resetToDefault` spellings
  answered 200 but had no effect. An empty value reset the variable. Exact
  spelling of a name matters; text with a quote needs carrier-specific
  encoding. The device stores the spelling of an enumerated word from its
  definition. A transaction with a pool was all or nothing.
- In the five-realm trial only the `common` variable propagated and required
  ConfigSync; `local`, `private_internal`, `private_local` and an absent realm
  did not. This is evidence for the tested build and variables, not a rule
  that qualifies all future builds or all variables.

## One versioned definition and one observation

Use the existing object kind, `sys::Db` and the shared value types. Add a
versioned description of each variable to the same observation contract. Do
not add a second database of the running values, or a method that accesses the
device outside the adaptor. The version of the description format is separate
from the BIG-IP software identity.

A definition set has these proposed fields:

| Field | Contract |
| --- | --- |
| Format revision | Initially 1. Readers accept the fields they understand. Unknown format revisions are unsupported, never silently treated as revision 1. |
| Source identity | Product, exact version and build, platform/defaults-file variant if relevant, and the source kind (running device or archive). A version without a build or a conflicting identity is insufficient to qualify a write from a definition set. |
| Provenance | Selected file role, verified identity at acquisition, acquisition time (or archive capture time when known), and a reference to the local source identity/digest record. Each field records which source supplied it. Keep the digest of an unsanitised source in its restricted local evidence store, not in exported metadata. Do not copy the original file into a definition cache, journal, fixture or published pack. An archive without an authenticated capture identity must say which facts it cannot establish. |
| Completeness | Complete for the particular source, partial, denied, malformed or unsupported. This applies to the definition set and to each field. Completeness of a file is not completeness of the live variable list. |
| Entry identity | Canonical bare lower-case SDK name and separately retained exact source spelling. An optional native route name has its own authority, build, carrier and observation provenance. A file heading is not a proved route name. Detect a duplicate, case collision or ambiguous definition instead of choosing the last one. Do not alter the case of enum values or arbitrary text. |
| Type and limits | Preserve the recognised source type and constraints, projecting to `ValueRange`. Represent an unknown type or constraint explicitly; do not turn it into unrestricted text. Keep each bound independently where the definition gives only one bound, and keep integer bounds exact. |
| Default | The typed default and its field state. An explicitly unset default differs from an unread default. A secret default is opaque. |
| Other information | `scf-config`, realm, description and any reviewed persistence or mutability information. Where the source does not establish a fact, use an unread state. An unrecognised realm stays unrecognised; it does not mean `common`. |
| Protection | A classification of the value/default and any metadata that could contain a secret. Unclassified or conflicting sensitive material is protected. A classification must never weaken an existing secret rule. |

Construct the set from exact-build `BigDB.dat` evidence, without assuming that
all copies or variants have the same content. Use the existing archive scopes
`Variables` and `VariableDefaults` and the controlled read of the defaults
file on a live device. Identify the applicable hardware/virtual variant with
evidence; when more than one candidate matches and they disagree, report a
conflict. Do not choose the first file by iteration order. Ignore historical
configuration-diff copies. Do not borrow the definition from the closest
version, another platform, another peer, or a current live device for an
older archive. If the matching source is missing, show the fields that were
read and mark the remaining ones unread. A versioned, sanitised definition
set may be supplied separately for an archive only when its identity really
matches. This is an explicit input, not a network lookup.

Use the same parser for device and archive definitions. Parse key/value lines
without splitting the value at a second `=`; keep comments associated with
only the correct entry. Preserve the difference between absent, empty and
explicitly unset data. Bound input length, entry count and nesting, and produce
structured diagnostics with the variable and field (not the raw line). An
invalid entry does not erase the other valid entries; its definition cannot
qualify a write. Do not permit a lossy decode to qualify a definition whose
meaning can have changed. The minimal supported set starts with the existing
file types `enum`, `integer`, `Integer`, `unsigned_integer`, `string`,
`ipaddress`, `ipaddress_mgmt` and `port_list`. Any additional source type or
constraint needs a reviewed parser and evidence before it permits a write.
In particular, the range text alone can be ambiguous about an unfamiliar type.
One-sided constraints, the distinction between an unrestricted limit and an
unknown limit, and enum word order/case need explicit tests. Preserve the
existing native value cases, including exact large integers, addresses with a
route domain, `Outside` for an observed value outside its range, and `Unset`
only for an explicit source fact. `Fit::Unknown` is not proof of permission.

The observation has two independent facts: the definition and the actual
value. Version-scoped metadata must not change the observed value, and an
outside-range value is still an observation, not an instruction to repair it.
Use existing `FieldState`, `Presence`, origin and provenance conventions.
A field that is not requested, not visible, truncated, unsupported or failed
must remain distinguishable. Use a protected opaque state for a secret. Do
not return the value or default in a generic raw field as an alternative to
the protected typed accessor.

## Canonical key and native name

Keep three things separate:

| Name | Use | Example (synthetic) |
| --- | --- | --- |
| SDK key | Stable bare lower-case `ObjectRef` name for view lookup, model links, planning, cache and journal identity | `lab.mode` |
| Definition name | Exact spelling of the section in each file, with its source role and identity | `[Lab.Mode]` |
| Native route name | Exact name proved by a live, authoritative reply on a specific carrier and build; use the validated carrier's name encoding | REST `Lab.Mode`, tmsh `lab.mode` (hypothetical, not an observed device fact) |

A native collection may supply a name, full path or locator. Check these
against the exact route contract before accepting its name for a named read;
no arbitrary URL or command from a reply becomes a destination. Preserve the
native spelling before canonicalising the key. A file definition can join a
live observation by the SDK key only when the join is unique and the identities
match. It cannot supply or override a native route name. A named response must
confirm the requested identity. If two distinct names in one source fold to
the same key, keep an ambiguity diagnostic, do not overwrite one with the
other, do not mark the key absent, and do not route a change by it.

For a lower-case native name on an already reviewed route the existing
named-read behaviour remains. Where a build requires a different exact
spelling, the later route slice must resolve it from a proved collection or
other qualified authoritative name mapping for the same authority, build and
carrier. An unproved mapping stays unsupported; do not guess, case-fold the
wire spelling, retry variants or rely on another carrier's naming convention.
The canonical SDK key continues to reject mixed case; callers use the
canonical key returned by enumeration. No new alias identity is introduced.
Metadata from a file, an archive or a peer cannot determine a live route.

The first metadata-read slice below records file spelling for provenance only.
It does not change `ObjectRef`, `check_name`, read routing, cache keys, fence
keys or saved runs. In the later checked-write slice the exact resolved route
name and its proof must be bound to the selected leaf and request alongside
the canonical key, and checked at re-read/recovery. Prior journal entries keep
their recorded native route and encoding; never rederive a different spelling
from a file. Ambiguity or a changed mapping blocks an affected write, or holds
an uncertain run under the existing recovery policy.

## Reads through the adaptor

| Source | Value and presence | Definition and information |
| --- | --- | --- |
| tmsh list, one or collection | Running value and name when the reply proves them; complete only when the list is complete and identities are unambiguous | `default-value`, `value-range`, `scf-config` as supplied. No invented description or realm. |
| REST object or collection | Same canonical running facts for the same authority and point in time; prove all pages for a complete list; keep the exact returned native name separately | Map `defaultValue`, `valueRange`, `scfConfig` to the same fields. Other information requires a qualified definition source. |
| SCF | Explicit saved values; a missing entry does not prove absence, default or a running value | No inferred range or default. A separate exact-build definition may supply the metadata, but never a running value. |
| UCS | Active saved file; omitted values remain unread unless another captured fact proves them | Active-file definition fields as supplied. Missing description or other information stays unread. |
| QKView | Active saved file plus separately identified captured running facts, if available and decoded | Matching defaults file enriches definitions; keep captured running and saved values distinct if they disagree. Do not treat the QKView as a live device. |
| Source without a matching definition or access to it | Normal read remains useful | Report the missing/denied/unsupported metadata and the reason. No extra privileged connection or hidden write. |

When live and file definitions disagree, expose the conflict instead of
silently taking a newer or more convenient range. The live reply is the
observation of what the device says now; preserve that fact and refuse a
change that needs the conflicting rule. A version or platform change
invalidates the joined definition. Data from one authority cannot validate a
write on another. Ordinary reads must still work without the administrator
shell. The opt-in metadata read can use the existing authorised file facet;
permission failure must not make an otherwise valid read disappear.

A caller uses the adaptor's device or archive `load`/view operations with a
`sys/db` key or kind. A proposed option requests the exact-build definition
and enrichment; its name and placement are for steward review. Direct
`variable_descriptions` remains compatible, backed by the common definition
parser when implemented. A typed `Db` exposes `typed_value`, `typed_default`,
`range`/`permits` and field states, plus the optional definition/provenance.
An archive is always read-only. The estate uses the same view per authority,
not a copy that loses field or source identity. A driver that lacks a requested
read reports that capability as unsupported rather than emulating facts.

Use the existing optional adaptor cache rules from chunk 16. A definition
cache is scoped to the exact source identity/digest and authority; there is no
implicit cache or automatic reuse of historical definitions for a write.
Protecting reads use fresh, uncached live facts and version evidence. The
observation records read time and the definition acquisition time separately.

## Commands and changes

Expose intent, not arbitrary command text. The existing checked transaction
is the sole public writer. This table describes the desired semantic coverage;
the exact native command inventory and flags still need the evidence request
below. Do not expose a native operation that the version's command set does
not support.

| tmsh operation | REST counterpart | Adaptor contract |
| --- | --- | --- |
| `list sys db` (collection and named reads, supported property selection) | Collection/object GET; qualified field selection | Typed view, field state, complete collection only with complete enumeration. |
| Supported `show` operation, if present in the exact syntax inventory | Equivalent read if the version gives the same fact | Return a typed fact or explicit unsupported; no alias that turns saved configuration into runtime state. |
| `modify sys db` with `value` | Checked PATCH of `value` through REST codec | Set the typed value. Use the existing `Draft` and checked transaction; no raw string setter that bypasses validation or secret handling. |
| `reset-to-default` of a named variable | Verified native reset effect (the recorded empty-value behaviour, never the no-effect flag) | Explicit reset intent. Name/default/range come from the fresh baseline; read back the actual default effect. A request to set empty text cannot mean reset. |
| Other command or option claimed by the exact tmsh help | Equivalent qualified operation if one exists | Record the semantics, privilege and scope before promising parity. Create/delete remain refused; the device owns the names. No unqualified bulk mutation. |

The desired state of a reset is the effective device default, including an
explicitly unset default. Retain the current clear-to-known-default semantics
for ordinary representable values and old journals. Review a dedicated reset
intent/encoding for defaults that cannot safely be represented as a set.
Choose native reset for a carrier/build only when qualified. A literal set to
the resolved default is an acceptable equivalent only when its exact effect,
including persistence, is proved. A REST acknowledgement alone establishes
neither reset nor equality. An empty value is reserved for the qualified reset
encoder, not for a normal set. Missing or conflicting defaults refuse a reset.
An already-default observation can be a no-op only when fresh facts prove the
intended effect and no additional persistence action is required.

A preview validates the canonical key and uniquely proved exact native name
for the selected carrier, current identity, writable value field, mutability,
type, permissible values, actual default and necessary scope.
The planner accepts a typed value only if the encoder can express it without
loss. Use the device's word spelling; preserve exact integers, route domains
and text. Check the carrier's quoting/escaping in the codec and compare the
canonical typed readback as well as the raw non-secret text where significant.
The existing planner allows `Fit::Unknown` with no proof from the range; for
full BigDB qualification propose a refusal for an unvalidated type or
constraint, unless a separately reviewed exact-build validator proves the
specific input. Review compatibility and migration of that policy before
implementation. A declared invalid value must be refused at preview with no
send. Runtime-owned settings, unknown mutability or uncertain scope must not
become writable merely because the variable was listed. Authorisation to read
is not authorisation to change. Native refusal remains a structured refusal.

Use the transaction and recovery contract of [checked execution](execution-contracts.md).
One leaf driver per transaction takes the same fresh baseline, lock and fence
as another configuration object. Include value, default, range, the relevant
versioned definition identity, selected native route name/proof and scope facts
in the comparison. Reject a changed baseline before send. A planned inverse
is the proved previous state, not the new default or an assumed state from a
saved file. If the old state
cannot be restored or safely compared, hold or refuse according to the existing
checked execution policy. The same applies if a version, realm, writable
status or sealed definition changes between preview and commit. A known no-op
has zero sends. A real accepted change has one logical effect, with native
transaction grouping where that build and route support it. Acknowledgement,
effect, and post-write persistence are distinct facts.

After an uncertain reply or restart, read on the recorded authority and leaf
using the existing journal and request ID. Compare against the sealed baseline
and desired outcome without relying on cache data. Prove what happened before
settling the run. Do not resend a reset merely because it would appear
idempotent. If the native evidence cannot distinguish an applied change from
an unknown or competing change, retain the existing in-doubt state and report
which evidence is missing. Old journals retain their recorded semantics;
unknown new metadata does not make an old uncertain send safe to replay.
The steward owns any recovery disposition that changes the device.

## Protection and native bindings

Use the existing secret resolver and reference mechanism. Classify both value
and default before projection, caching, error construction or planning.
Unknown sensitive material and raw carrier replies stay protected; metadata
such as enum words and comments are also screened before display. A secret
reference resolves only in the protected send path. Do not put resolved
values, clear defaults, raw payloads or unkeyed value hashes in a preview,
error, journal, debug output, evidence file or generated SDK data. A reset of
a protected variable must use a qualified protected operation and retain only
the permitted opaque comparison/effect evidence. If it cannot be validated,
compared and reversed within the existing secret contract, refuse or hold it.
Do not silently treat an opaque value as equal to another because both are
redacted. Preserve the existing restrictions on archive exports and protection
of administrative variables.

Every language projects the same definition and observation through its native
API; do not implement independent parsers or validators. Keep existing typed
value accessors and the raw non-secret view. The C ABI uses versioned/tagged
values, explicit field status and exact integer carriers, with the established
ownership/lifetime rules. C++ and the other native bindings use their current
native types, extending them only through an approved compatible API. Node.js
and TypeScript must preserve exact `uint64` values (including those greater
than `2^53`) and narrowing of tagged states. Java/Kotlin, Go, Python, Ruby,
Swift and Tcl must retain the same exact values, absent-versus-unset semantics,
protected errors and structured metadata. Do not use a floating-point JSON
number for a value that the binding cannot represent exactly. Browser/WASM and
protocol/offline surfaces give the supported archive facts only; no live writer
is implied. Verify the actual installed export inventory; the present
[binding coverage](../../bindings/coverage.md) describes the metadata surface
as incomplete, while the repository has variable-value tests for the native
bindings. A test source in this tree is not an installed-package result.

## Proposed first implementation slice: B17-M1 (metadata read only)

Request separate approval for one candidate in `bigip-control-rs` on the
steward-assigned base. The slice prepares the common definition parser and an
explicit read-only adaptor metadata facet for a single already authorised
live authority. It is not a new driver, a bulk read of an estate, a native
binding expansion, a write qualification or a change to the default view.

### Scope and interface

- Keep the work in `crates/adaptor/src/codec/variables.rs`,
  `crates/adaptor/src/variable.rs`, the existing file-read/identity adaptor
  boundary (`crates/adaptor/src/files.rs`, `crates/adaptor/src/appliance.rs`)
  and focused adaptor tests. The names of new Rust-only types and the opt-in
  call are proposed: `Appliance::variable_metadata(call)` returns a separate
  `VariableDefinitions` report with read/provenance status. It does not
  mutate or enrich a `View`. If implementation needs a change outside these
  files or a new dependency, return to the steward before extending scope.
- Reuse the already authorised defaults `BigDB.dat` read and its size/access
  limits, using exactly the same control and file authority. Reuse the
  appliance identity contract; its current `DeviceIdentity` supplies member,
  version and build, not a proof of product/platform. Require the same proved
  identity at the metadata acquisition boundary and record source/role and
  acquisition time. If identity changes, the file carrier cannot be bound to
  that authority, or the applicable file variant/product/platform is not
  established, report unverified/unsupported metadata where affected. Do not
  invent the missing provenance, probe additional files without approval, or
  retry with elevated credentials. Only the exact authorised source is read;
  no file writes, save, reset or other operation.
- Decode the source into structured definition facts, including the canonical
  key, exact file spelling, field status, recognised range and metadata, and
  safe diagnostics for unknown/conflicting entries. Do not retain native
  route names inferred from the file or retain clear secret values. For this
  slice no metadata report, even one with complete provenance, is a write
  admission source. No implicit cache; do not expose original file bytes or
  a digest of a secret value. Keep the active/archive reader unchanged until
  the explicit later archive-projection slice; exercise common parser
  behaviour with synthetic active/default file texts only.
- Do not change `catalogue/variables.toml`, `bigip-conf-tree-rs`,
  `bigip-archive-rs`, shared dependencies, drivers, `ObjectRef`, the planner,
  journal or execution contracts, capability records, control facade API,
  installed bindings, generators or existing view serialisation. The new
  explicit facet can be reviewed internally before any public SDK projection.
  A different exact native route is still a later separately reviewed
  carrier change. No archive or ordinary read is forced to call the facet.

### Compatibility and migration proof

Current readers include `Device::variable_descriptions` (through
`Transfer::variable_descriptions`), the `Db` typed accessors and generic view
loaders used by bindings, archives and downstream readers. Preserve their
signatures, normalised lower-case keys, typed values, field states, errors,
source selection and read footprint. Do not change the `Description` struct
or start requiring exact-build identity for the legacy file-description
method. It has historically returned a lower-case map of optional text/realm
and refused a caller lacking the authorised shell. Older callers must not
need a new connection, product/platform input, a metadata pack or a migration
of their saved documents. The explicit report is additive and readers can
choose it at a later point; missing metadata cannot be substituted for
missing observations.

Use the existing parser behind the legacy projection only if old behaviour is
proved unchanged on the supported inputs. First isolate the new report path;
if preserving legacy parse/error/duplicate semantics cannot be demonstrated,
leave the old path unchanged and submit the discrepancy as a separate review.
Do not silently migrate a legacy map to the strict collision/error policy. No
new reader should rely on a legacy ambiguous projection as definition proof.

The first-slice handoff requires baseline-versus-candidate evidence at the
same dependency pins, not just successful new tests:

| ID | Predicate and intended local test |
| --- | --- |
| B17-M1A | Extend `codec::variables::tests` with synthetic mixed-case headings, duplicate/case collisions, unsupported type, missing field, one-sided limit, malformed bytes and a protected sentinel. The metadata report retains exact file spelling and canonical lookup only when unique, never claims a native route, keeps omissions explicit and does not leak the sentinel. Reuse the existing comment/`=` parser regression. |
| B17-M1B | Extend `only_a_device_shell_gives_the_descriptions_of_the_variables` in `crates/adaptor/src/files/tests.rs` and a focused appliance identity fixture. At baseline and candidate the old method has the same two lower-case map rows, text/realm and missing-shell denial, no extra native calls. Explicit metadata read succeeds only for proved matching source identity, or returns partial/unverified facts; refused access has zero file reads and mismatched before/after identity never claims verified provenance. Count carrier calls, all read-only; no unexpected requests on ordinary load. |
| B17-M1C | Replay `crates/adaptor/tests/variables.rs` and `crates/control/tests/database_variable.rs` unchanged against baseline and candidate. Compare exact canonical keys, raw non-secret and typed value/default/range, `FieldState`, presence and unsupported/secret errors across REST/tmsh/SCF/UCS/QKView. Old mixed-case keys still refuse, and legacy native request sequences stay unchanged. Compare the existing public serialised view projection where available; otherwise compare a deterministic field-state export from the existing observer API in the same fixture harness. Remove only nondeterministic read timestamps; no added fields or change to the meaning of an existing field. |
| B17-M1D | Source and consumer boundary: prove no changed generated files, dependency pins, public control/ABI exports, fixtures or journal format. Run locked offline checks/tests only when separately approved and available; report exact commands, revisions, baseline/candidate results and any inability to compare. Installed-binding compatibility remains unqualified until B17-I1; a source check is not an installed test. |

Proposed local replay of existing test targets:

- `cargo test --locked --offline -p bigip-adaptor --lib codec::variables::tests`
- `cargo test --locked --offline -p bigip-adaptor --lib only_a_device_shell_gives_the_descriptions_of_the_variables`
- `cargo test --locked --offline -p bigip-adaptor --test variables`
- `cargo test --locked --offline -p bigip-control --test database_variable`

Run the new focused metadata and identity fixtures in the candidate too.
Confirm the selected test targets against the approved implementation base.
If the required fixture or offline dependencies are missing, record the exact
blocker and preserve the design-only or partial checkpoint. Nothing in B17-M1
promotes a public operation or substitutes for the later acceptance predicates.

## Acceptance and evidence gates

These are predicates for a later implementation, not completed tests.
Coordinate the precise test names, package and dependency revisions after
steward approval. No new capability record is inferred from raw native evidence.

| ID | Boundary | Pass predicate |
| --- | --- | --- |
| B17-F1 | Definition fixture | Synthetic exact-version, build and variant fixtures decode to the same metadata on each path. Check ordered and case-sensitive enum words, signed/unsigned endpoints and values above `2^53`, one-sided bounds, string lengths, addresses/ports, unset/empty/outside values, unknown types, duplicate/case collisions, distinct canonical/file/native names, malformed or truncated input, conflicting sources and a mismatched version. Unread fields remain unread; invalid/unknown rules cannot silently qualify a write. |
| B17-F2 | Read/archives fixture | Extend `crates/adaptor/tests/variables.rs`: normalise named/collection REST and tmsh facts; compare overlapping SCF/UCS/QKView facts including metadata and field states. A partial saved source never invents missing variables/defaults. Distinguish captured and running values, verify distinct read times and denied metadata reads without discarding known value facts. When separately released, prove the exact case-sensitive native name on each carrier, mismatch refusal, and no route guessing. |
| B17-F3 | Planner/codec fixture | For each supported carrier, verify valid typed sets, reset intent and inverse, exact text encoding, no-op zero sends, and invalid/ambiguous/secret/unauthorised changes refused before send. Fresh checks of version, value, range, default and scope reject drift. A reset acknowledgement without its effect does not pass. Exercise mixed object transaction failure and cache invalidation. |
| B17-F4 | Recovery fixture | Simulate refusal, loss before send, loss after effect, process restart, duplicate request ID, subsequent external change and restore of older configuration. Assert one effect only, no duplicate send, held uncertainty where required, and correct inverse. Replay prior journal formats and ensure all write-protecting reads bypass the cache. Use a synthetic secret sentinel and assert it is absent from every serialised/public error, preview, log, cache and journal. |
| B17-I1 | Installed bindings | From clean installed consumers of the exact approved package and dependency revisions, use the common synthetic archive and a canned live device. Assert the native typed values, exact large numbers, metadata states, no-op/refused write/error shape and protected handling in every supported binding, including offline-only surfaces. Preserve coverage counts and generate manuals/examples from the approved sources. |
| B17-L1 | Qualified single-device read/change/reset | On the named isolated build with a steward-approved harmless writable test variable and an independently named readback, verify matching version and metadata, REST/tmsh parity, known valid change, native refusal of disallowed input (or fixture refusal before SDK send), exact reset effect, repeat/no-op and restoration of the original value and saved state. Record audit/effect counts and privilege. A native 200 without readback is a failed predicate. |
| B17-L2 | Qualified recovery | On an approved isolated guest and exact candidate, qualify lost acknowledgement before/after effect and restart under the existing checked transaction contract; same request ID, same authority, no duplicate writes, actual prior/effective default state and safe disposition of any held journal. Verify cleanup independently. |
| B17-L3 | Qualified pair | On a separately reserved pair, establish versions, roles, sync baseline, exact approved harmless variable per observed realm, and independent pre/post readbacks of both peers. Qualify common propagation and local/private/unknown-realm non-propagation for the exact cases, plus reset and recovery at the approved boundary. Compare native values, saved effect where applicable and the expected final sync state; one approved coordinator owns shared configuration and ConfigSync. No implicit sync or failover by a variable accessor. Restore original values, provisioning/roles/isolation and agreed pair state, and account for every journal before release. |

The live cases require a separate named booking, exact SDK revision/package,
role, prerequisites and approved variable list, rollback point, permitted
scope, starting peer configuration and expected final state. A secret test
uses only an approved synthetic sentinel; never change an operational secret
to qualify this feature. Stop on changed baseline, unexpected side effect or
uncertain authority. Do not convert an unresolved journal to a success because
the intended value is present. Fixture, installed, raw lab observation,
qualified SDK lab and hosted evidence are separate rows.

## Requests to the local relay (B17-D1, refined at revision 2)

Through b00 only, ask btt to inspect already recorded lab1/lab2 evidence for
BIG-IP 21.1.0.4 build 0.0.3. The design is at control base
`04446decb55a0b3de57efdea3a4eb7bb062335a086fe9b6a957d4c9de63ce552`;
this is not the revision of the historical raw trials. For each answer give
the exact local evidence path (under `~/src/bigip-extract` on igor3), capture
date, observed guest role/build/platform where recorded, and a section/record
locator. Identify the source's local digest/provenance record by pointer, not
by copying the unsanitised source or its digest into a work repository. If a
fact has no local provenance, answer "not recorded". Do not make a new
capture, reservation or guest operation to answer these questions.

| ID and priority | Specific local evidence to reconcile | Minimum sanitised answer and decision |
| --- | --- | --- |
| B17-D1a (M1 prerequisite) | `labq-bigdb-archives-2026-12-24.txt` and recorded active/default `BigDB.dat` extract inventory | Product, exact version/build, platform, applicable active/default file roles/variants, whether acquisition identity is linked to the file, and local provenance pointer. Count source types, attributes, unknown constraints, one-sided bounds, duplicate/case-colliding headings and omitted default/value fields; give synthetic field shapes only. This decides the M1 supported metadata set and what must remain unverified. |
| B17-D1b (route design, later gate) | From `labq-bigdb-archives-2026-12-24.txt` and `labq-bigdb-writes-2026-12-24.txt`, the preserved file headings, named and collection REST/tmsh observations and case-refusal record | Per carrier, confirm whether the displayed native name, accepted named-route spelling and original file heading agree exactly, differ only by case, or were not compared. Return counts of folded collisions, distinguish name spelling from enum word spelling and identify whether the collection result proves a named route. Use an anonymised case pattern such as `Lab.X`/`lab.x`, outcome and local evidence pointer, not real variable values or raw requests. This unblocks the later native-name mapping and mismatch fixtures; it is not permission for route implementation. |
| B17-D1c (archive slice, later gate) | From `labq-bigdb-archives-2026-12-24.txt`, the exact SCF/UCS/QKView captures and identity record; from `labq-bigdb-roles-2026-12-24.txt`, the metadata-read role outcome | Confirm which captures prove product/version/build/platform, whether the recorded QKView running facts and saved facts have independent locators, the recorded counts of missing versus present entries, and whether any omission actually proves a default. Confirm the already observed shell metadata denial versus normal list access. This decides source precedence and incomplete/denied field states. |
| B17-D1d (write and pair slices, later gate) | `labq-bigdb-writes-2026-12-24.txt` and `labq-bigdb-configsync-2026-12-24.txt`, saved help/command inventory, reset effect and realm trials | Confirm recorded supported command/option inventory (including whether `show` is supported), reset versus no-effect acknowledgement and saved-effect status, role/type/mutability gaps, and the five existing realm cases by synthetic label with independent peer readback and sync outcome. This informs later reset/recovery and pair case selection. No new operation requested. |

The historical evidence names above are pointers from the repository lab
summary; their exact local paths are to be confirmed by the relay. The counts
and classification outcomes may be relayed, but no real variable values,
secret defaults, sensitive comments, raw requests/output, device identifiers
or account details may leave the local restricted evidence store. All source
material and digests of unsanitised captures remain there. If B17-D1a is not
proved from the existing record, M1 may cover synthetic parsing only after a
separate approval; exact-build device attribution stays unqualified.

## Decisions before implementation

1. Approve the definition envelope, exact-version matching and conflict
   policy. Confirm where the shared types belong with chunk 15 and the sibling
   pins. No change to a generated model or binding before coordination.
2. Approve the stricter treatment of unknown ranges and mutability, protecting
   reads and the explicit reset intent, including compatibility with the
   existing clear operation and journal format. Coordinate with chunks 2 and
   16 on checked execution and cache contracts; chunk 5 owns compatibility.
3. Approve B17-M1 only as the first separately released candidate, after
   reviewing B17-D1a and the compatibility proof. Then independently review
   native route-name mapping and archive/live projection, planner/codec and
   protected recovery, and native bindings and coverage in that order. Keep
   existing public records unchanged until the exact fixture, installed and
   lab predicates pass. No approval of this design implies a later slice.
4. Review the local evidence summary and book each live case independently.
   No booking, implementation, publication or hosted dispatch is part of this
   design release.
