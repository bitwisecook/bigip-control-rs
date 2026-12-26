# Database variables (BigDB)

[Plan](../plan.md#acceptance-and-release) · [Layers](layers.md) · [Object model](object-model.md) · [Adaptor](api/adapter.md) · [Secrets](secrets.md)

Status: proposed for steward review. Chunk 17, Release-002, control base
`04446decb55a0b3de57efdea3a4eb7bb062335a086fe9b6a957d4c9de63ce552`.
This page authorises no implementation, capability record or live test.

## What the library has

`sys/db` is an object kind with a bare lower-case name, outside all partitions.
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
| Provenance | Selected file role, verified identity at acquisition, acquisition time (or archive capture time when known), and digest of the local source file. Each field records which source supplied it. Do not copy the original file into a definition cache, journal, fixture or published pack. An archive without an authenticated capture identity must say which facts it cannot establish. |
| Completeness | Complete for the particular source, partial, denied, malformed or unsupported. This applies to the definition set and to each field. Completeness of a file is not completeness of the live variable list. |
| Entry identity | Canonical bare lower-case variable name. Detect a duplicate, case collision or ambiguous definition instead of choosing the last one. Do not alter the case of enum values or arbitrary text. |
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

## Reads through the adaptor

| Source | Value and presence | Definition and information |
| --- | --- | --- |
| tmsh list, one or collection | Running value and name when the reply proves them; complete only when the list is complete | `default-value`, `value-range`, `scf-config` as supplied. No invented description or realm. |
| REST object or collection | Same running facts for the same authority and point in time; prove all pages for a complete list | Map `defaultValue`, `valueRange`, `scfConfig` to the same fields. Other information requires a qualified definition source. |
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

A preview validates the exact name, current identity, writable value field,
mutability, type, permissible values, actual default and necessary scope.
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
versioned definition identity and scope facts in the comparison. Reject a
changed baseline before send. A planned inverse is the proved previous state,
not the new default or an assumed state from a saved file. If the old state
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

## Acceptance and evidence gates

These are predicates for a later implementation, not completed tests.
Coordinate the precise test names, package and dependency revisions after
steward approval. No new capability record is inferred from raw native evidence.

| ID | Boundary | Pass predicate |
| --- | --- | --- |
| B17-F1 | Definition fixture | Synthetic exact-version, build and variant fixtures decode to the same metadata on each path. Check ordered and case-sensitive enum words, signed/unsigned endpoints and values above `2^53`, one-sided bounds, string lengths, addresses/ports, unset/empty/outside values, unknown types, duplicate/case collisions, malformed or truncated input, conflicting sources and a mismatched version. Unread fields remain unread; invalid/unknown rules cannot silently qualify a write. |
| B17-F2 | Read/archives fixture | Extend `crates/adaptor/tests/variables.rs`: normalise named/collection REST and tmsh facts; compare overlapping SCF/UCS/QKView facts including metadata and field states. A partial saved source never invents missing variables/defaults. Distinguish captured and running values, verify distinct read times and denied metadata reads without discarding known value facts. |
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

## Request to the local relay (B17-D1)

Through b00 only, request a minimal sanitised evidence summary from btt for
control `04446decb55a0b3de57efdea3a4eb7bb062335a086fe9b6a957d4c9de63ce552`.
Use the already recorded 21.1.0.4 build 0.0.3 lab1/lab2 extracts. This is a
request to inspect existing evidence, not to reserve or access a guest.

- Confirm full product/version/build/platform identity, exact active and
  applicable defaults file roles/variants, local file digests and evidence
  pointers; report type/attribute names, counts by type and recognised realm,
  duplicates, omitted values/defaults, one-sided constraints, enum ordering,
  unknown constraints and ambiguous platform variants. Do not return any
  real variable values, secret default, comments containing sensitive text,
  raw file, device identifiers or account information. Use synthetic examples
  of the shape where needed. This unblocks the versioned schema and parser
  coverage decisions.
- Confirm which archive captures have exact version/build/platform provenance,
  the count/reconciliation of live versus saved entries, the source of the
  QKView captured running data, and whether omitted values are ever proved to
  mean the default. Reference the stored archive observation and distinguish
  known absence from an unreported fact. This unblocks archive precedence
  and completeness rules.
- From the saved command/help and raw trials, return the command/option
  inventory and support/refusal matrix for `sys db`, including whether `show`
  exists; the semantic reset/readback and saved-effect outcomes, and any
  known gaps in role, type, unit or mutability information. Identify the five
  realm cases by a harmless synthetic label, the recorded peer readback and
  sync outcome, and the exact local evidence pointer. This unblocks the
  command mapping, validation policy and later selection of a safe lab case.
  Do not repeat the trials or change a guest for this request.

The recorded evidence names are `labq-bigdb-archives-2026-12-24.txt`,
`labq-bigdb-roles-2026-12-24.txt`, `labq-bigdb-writes-2026-12-24.txt`, and
`labq-bigdb-configsync-2026-12-24.txt`. Confirm their actual paths/provenance;
these names alone are not new evidence. All original material and hashes of
unsanitised captures stay in `~/src/bigip-extract` on igor3. Relay only the
minimum sanitised findings and local pointer, or state that a fact is not in
the existing evidence.

## Decisions before implementation

1. Approve the definition envelope, exact-version matching and conflict
   policy. Confirm where the shared types belong with chunk 15 and the sibling
   pins. No change to a generated model or binding before coordination.
2. Approve the stricter treatment of unknown ranges and mutability, protecting
   reads and the explicit reset intent, including compatibility with the
   existing clear operation and journal format. Coordinate with chunks 2 and
   16 on checked execution and cache contracts; chunk 5 owns compatibility.
3. Approve the separately scoped implementation sequence: common definition
   reader and archive/live projection; planner/codec and protected recovery;
   then native bindings and coverage. Keep the existing public records
   unchanged until the exact fixture, installed and lab predicates pass.
4. Review the local evidence summary and book each live case independently.
   No booking, implementation, publication or hosted dispatch is part of this
   design release.
