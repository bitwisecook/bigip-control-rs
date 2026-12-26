# WB-134: proposed exact-build live inverse replay

Status: **offline procedure only.** No booking, installation, appliance call,
capability promotion, or dispatch is authorised by this document or by the
private fixture catalogue. The steward (`b00`) owns the booking and the live
acceptance decision; `btt` on igor3 operates the reserved guest.

## 1. Identity and reservation

Use control revision `44f6a6f5269e87c1449d9a148e50c4f3c2d088e70337acb782027ba24fbadb60`
(the correction under test; the later documentation checkpoint adds no code),
base `2e050eb6e5a60b82be33fb693f242d34c3403a8b1c15d7a8db944968029c7948`,
conf-tree `aaf98a535470c36b57d14c4b006c15e092d89f5dc73c91396b5e4010857d0e48`,
and archive `b4c1e34eb4df44e639d97070c4538a6cb7e2baa4f7d6027e1fb401fa881f39f2`.
Lock dependencies and record the actual binary, input declaration and private
catalogue digests. Build with `document-types` and the locked dependencies
before the booking. Run the public and private suites in [README.md](README.md)
with no appliance connection.

Request **WB-134 inverse replay**, lab1 (tank VM 213), BIG-IP 21.1.0.4 build
0.0.3, independently confirmed Active/Standalone. Use the existing pinned
management route and cached Administrator HTTPS only. Require a verified TLS
peer, the exact self-device identity, no default internet route and phone-home
off. Do not retry credentials, request credentials interactively, disable TLS
verification, or run this against a paired or production device. Recheck these
facts at the start; the previous read-only report is not a reservation.

BTL1-RO-001 was released at 12:18 UTC on 2026-12-26. Lab1 (tank VM 213)
matched its existing TLS pin and cached Administrator HTTPS returned HTTP 200
on exactly one `GET /mgmt/tm/sys/version`, BIG-IP 21.1.0.4/0.0.3. There were no
other reads, retries, tokens, writes or journal activity. The local evidence
pointer is `btl1-ro-001-lab1-2026-12-26.md` in the device-branch extract. This
establishes one management read, not installation, AS3 readiness, current
partition inventory or paired topology. LocalRelay-002, accepted at 12:20 UTC,
selects lab1 standalone before any HA rebuild; the local matrix is `btl1-localrelay-002-lab1-readiness-2026-12-26.md`.
Lab2 is historical evidence only. Recheck all prerequisites in a fresh lab1
booking. Do not contact either guest from this offline procedure. Restore
lab1's verified isolated standalone baseline and obtain b00's acceptance before
b01 can request any separate paired topology work. Preserve HA-004's held
receipt; its disposition is outside this scope.

The AS3 package is `f5-appsvcs-3.56.0-10`, with cached RPM SHA-256
`69a9779a724edb9705ec22eb466f39a34d8facbc2f92336ce4ec088296d3530d`.
The local relay verified the adjacent checksum and exact package source; the
provenance pointer is `wb-134-historical-2026-12-25` in the local extract. Before
installation or use, verify the staged public package bytes and identity again;
retain the package origin, checksum and installed RPM/AS3 info version and
release locally. No network fetch from a guest. The latest inventory had no
AS3 RPM, so installation is a separate configuration change: book offline
staging, installation and eventual removal or a documented retained package,
with the steward's rollback point and expected final service/package state.
Do not reinstall, reset, split HA or remove an existing package unless that
separate scope is approved. No package action in this replay by default.

Require the exact lab1 rollback point **before** the package booking: VM 213's
snapshot/backup identity, UTC, storage location, checksum where applicable,
matching self-device, build, standalone role, provisioning and package/service
inventory, fresh running and saved configuration fingerprints and isolation
settings. The local relay must demonstrate that the point is for VM 213 and
matches the fresh baseline; a label such as `clean` or a snapshot of another
VM is insufficient. Verify the supported restoration method, expected saved
and running state, and absence of active/held journals before using it. No
matching point is established by BTL1-RO-001 or the sanitised matrix alone.
If there is no matching point, ask b00 for a separate approved baseline/rollback
scope; do not install. For an approved offline install, use btt's reviewed local
package-manager runner for the SHA-verified RPM only; record exact command,
result, installed inventory and AS3 info, and compare the non-AS3 baseline.
No internet or unreviewed install script. After all live cases settle, use the
approved exact offline uninstall/restore procedure and verify the original
running and saved fingerprints, package/service inventory, role, provisioning,
management identity, routes and phone-home. If a VM rollback is needed, it is
a separate explicit named operation with reason, rollback point and expected
final state; never replace the guest while a journal may still be active.

Request a 90-minute exclusive reservation (or a shorter steward-approved
window with cases split at clean boundaries). If there is no approved package
setup, stop before booking the write cases. Allocate one local evidence and
journal area, mode 0700, beneath `~/src/bigip-extract/extract-21.1.0.4/device-branch/`
on igor3, with a unique run suffix. A reservation is valid only after all of the
following checks:

- Inspect the guest's pending journals, outstanding AS3 tasks and owned scratch
  objects. No other writer, task, uncertain attempt or journal may touch the
  reserved names or their shared dependencies. Resolve or hold any earlier
  journal with the steward before using the guest (section 5).
- Reserve two new partition/tenant names `WB134A_<suffix>` and
  `WB134B_<suffix>` (letters, digits and underscore only; use the same suffix
  throughout). Confirm neither a declaration nor the native partition nor any
  ownership claim exists for either name. Unknown is not absence. Reserve
  no third writable footprint. The optional protected case later reuses A
  after proved full cleanup and a distinct request ID. Names are chosen and
  checked once, then recorded in the booking.
- Identify an existing unrelated control tenant, if present, with read-only
  ownership and independent native/declaration readback. If none exists, do
  not create a third tenant in this booking. The two-tenant test can prove only its own footprint; do not claim a permanent
  sentinel test. The control is not changed during any case.
- Capture the complete partition set, tenant inventory, independent native
  object/reference inventory in the reserved partitions, and a sanitised
  summary of the relevant Common/Shared configuration. Require sufficient
  storage, no shared object writes (including nodes in Common), and a recorded
  rollback point. Confirm that there is no traffic path to the test objects.
  The steward owns all shared configuration, ConfigSync and failover.
- Authorise named-tenant AS3 comparisons, selective asynchronous commits,
  named readbacks and task lookups only for the cases below. A dry run is a
  POST and may update AS3's metadata and temporary objects; it is not a
  read-only reservation. The optional native-drift case needs a separate
  explicitly named native edit with before/after and reversal; do not use a
  guarded API bypass. No save, group sync, external reference fetch, listener,
  traffic generation, global declaration replacement or native partition deletion.
- Before each write case, permit only the approved **private** exact-build
  record(s) for `sys/as3-tenant`, route `route:rest-as3-tenant:1`, operations
  `deploy@3.56.0-10`, `remove@3.56.0-10`, `restore@3.56.0-10` as applicable.
  The fixture overlay describes the shape, not live qualification. The steward
  must approve the separately staged lab-only records and verify that the
  catalogue used by the runner contains no broader grants. Never alter or
  publish the public catalogue to get past a gate. For the public refusal
  phase, use the public catalogue alone in a fresh process.

## 2. Inputs and observation rules

Use the small pool-only declaration below, substituting **only** the booked
name, service port and schema version. It has no virtual server, URL, credential,
shared reference or external service. The address is from the documentation
range and is not a serving target. The schema accepted by the exact installed
package must be checked in the preview; if the package places a node in Common,
creates traffic-bearing state, or adds any object outside the reserved tenant,
stop before commit. Do not add a shared object to make a preview pass.

```json
{
  "class": "ADC",
  "schemaVersion": "3.50.0",
  "WB134A_example": {
    "class": "Tenant",
    "A1": {
      "class": "Application",
      "web": {
        "class": "Pool",
        "members": [{"servicePort": 80, "serverAddresses": ["192.0.2.11"]}]
      }
    }
  }
}
```

A uses schema `3.50.0`, port 80. B uses schema `3.50.0`, port 81, and a distinct
TEST-NET address `192.0.2.12` (substitute the address for B only). No user data.
For the later-target case A uses port 82 on a subsequent reviewed deployment.
The SDK's named removal generates `schemaVersion: 3.0.0`; record the actual
root version seen by A after that removal rather than assuming it. In
particular, the historical trace did not say what every root field's value was.

Use a new request ID `wb134-<suffix>-<case>-<step>` for every distinct forward
transaction (record the actual run IDs). Retain the same request ID, journal,
authority and device identity when recovering that transaction. Use one durable
primary journal and a separate durable journal/owner for the independent
writer of B, not two copies of a live journal. The target-drift deployment uses
A's original owner and journal, not a bypass of ownership. Use distinct
instances for the independent readback, with the exact same pinned SDK, and
a GET-only transport guard; do not use a recovered or cached SDK view as evidence of
what the other writer did.

The local runner uses these public blocking API calls, with the approved
connection and credential provider (the examples are not a live harness):

| Action | Exact API sequence and check |
| --- | --- |
| Plan A or B | `Declaration::from_json`, `device.as3_workload(&declaration, tenant, owner, Some(request_id))`, `tx.compare(&call)`, `tx.tenant_reviews()`, `tx.preview()` |
| Commit | Only after checking all blockers, irreversible effects, qualified exact route, and named native diff: `tx.commit(&call)`; require `is_committed()` for an attributable forward run |
| Read | `device.load(&call, Read::key(ObjectRef::new("sys/as3-tenant", "/<tenant>")))` from a new reader; test `Observation.presence`, `bigip_planner::as3::stored`, partition and lock presence. GET the named native partition and its objects and the full partition inventory independently too |
| Evidence | Read the matching `RunRecord` from the durable store (`FileStore::open`, `Store::get`) with no raw journal dump. For full readable observations compare `bigip_adaptor::port::baseline_digest` and `as3_readback_digest`, and verify `as3_readback_matches` against the record's `readback` |
| Inverse | Reopen the original journal; `adaptor.run(run_id)?.status()` first, then `adaptor.run(run_id)?.outcome(&call)?.revert(&call)` **only** for the approved committed run. Retain the returned inverse run ID and status. `outcome` can drive an unfinished run and therefore is not a journal-only read |
| Named cleanup | `device.as3_retirement(tenant, owner, Some(cleanup_id))`, compare, review and commit within the approved cleanup scope. Require explicit proof of absence after the commit |

Every request trace counts separately: GETs, dry-run POSTs, native deploy POSTs
(including the selective named inverse), task polls, AS3 temporary file
operations and any other native write. Record send counts at the transport
boundary, not just at the journal. Record whether the request was answered or
its reply was lost. Record the sanitised request shape (target count/name,
action, `updateMode`, `persist`, attempt/task attribution and lock-key
presence) without request/response bodies or lock values. Refuse any native
commit shape other than one booked Tenant, `action: deploy`,
`updateMode: selective`, `persist: false`, no group sync, no remote target.
For a removal the sole Tenant has no Application. Never use AS3 `action:
remove`, AS3 `DELETE`, a complete declaration or a native partition delete.

Check and record the complete before/after partition set on *every* commit or
inverse. Only the expected named partition can appear/disappear; successful
HTTP or task status alone is not proof. For each other tenant and the control,
record presence, stable target-body and lock-key equality, projected digest
when attributable, and independent native readback before/after. Do not
require global timestamp or request ID equality. A partition difference,
unknown readback, unclassified envelope/dependency change, extra tenant task
result or native drift outside the named scope stops the sequence in doubt.

For A use a local, structural comparison of the actual named GET envelopes,
without emitting values: report normalised JSON pointer paths and equality of
the target body, lock key, partition and applicable dependencies. The only
allowed differences for the positive trace-61 cases are root `/id`,
`/controls/archiveTimestamp` and `/schemaVersion`. This SDK already omits root
`id` from its ordinary stored observation. No recursive removal of matching
field names; preserve other controls, constants, Common/Shared and all tenant
fields. Compare the projected evidence separately from the full restore
payload. Missing, unread, protected or otherwise unattributable state cannot
be made complete by hashing a subset. Adaptor native dry-run and strict
pre-send checks still apply even where the inverse proof matches.

## 3. Cases and stop points

Perform each case from a proved clean scratch baseline. Run the cases in the
order below, each with a fresh request ID for A, and ensure the previous case
has settled and its cleanup is verified before continuing. Record the maximum
number of effectful AS3 submissions; dry runs and independent reads are not
counted as a deployment, but they are traced separately. The table excludes
temporary file cleanup. Do not create a separate sentinel in this booking.

| Case | Sequence and acceptance | AS3 submissions |
| --- | --- | ---: |
| 0 public refusal | With no private records, compare new A, confirm the exact deploy capability blocker, attempt the reviewed commit only to verify `bigip.qualify.capability`. A and B remain absent. | 0 |
| 1 immediate inverse (trace 60) | Commit A. Verify complete independent readback, recorded `as3-tenant-v1:` digest and same target proof. Immediately revert A's committed outcome. Verify A declaration and partition absent; B/control unchanged. | 2 |
| 2 unrelated deployment (trace 61) | Commit A, capture its proof. Independent writer commits B. Read A and B anew. Require A target, lock, partition and dependencies equal, changed ordinary digest attributable only to allowed root metadata, and unchanged projected digest equal to the original receipt. Revert A. B and control remain exactly as before this inverse. Clean B through its own reviewed named retirement or attributable inverse. | 4 incl. B cleanup |
| 3 unrelated deployment and removal (trace 61) | Commit A, capture its proof. Independent writer commits B, then retires B by name. After each step read both; require B present then absent, A still complete and unchanged at target and dependencies, envelope-only differing paths and the same projected receipt. Require a witnessed root `schemaVersion` difference during this sequence for the full schema-version claim. Revert A; both A and B absent, control unchanged. | 4 |
| 4 subsequent target drift | Commit A, then commit a separately reviewed A port change (80 to 82) under the same owner. Read fresh; target content differs and the prior scoped digest no longer matches. Attempt the **old** A inverse: require `bigip.preview.changed`, zero additional deploy POSTs, later A state intact. Undo the later run under its own proven receipt to restore the previous declaration if the exact restore route is approved; verify the native port and restored content. Do **not** retry the old inverse merely because content now resembles the old state (lock/evidence may differ). Fresh named retirement of A after another review is the planned cleanup. | 4 incl. restore and cleanup |
| 5 native drift, separately booked | Commit A and prove receipt. If a distinct approved native writer is available, make one non-secret scratch change within its partition using the separately reviewed operation and rollback point. Keep AS3 stored declaration/lock unchanged and independently verify the native drift. The old inverse must refuse with `bigip.qualify.irreversible` (or an earlier, explained fail-closed native-drift blocker); zero additional deploy POSTs. Restore only that native field by the approved reversal, then perform a new reviewed named cleanup. If the operation is not booked or cannot preserve the guard, mark this case fixture-only. | at most 2 AS3; native edit/reversal tracked separately |
| 6 lost reply, separately booked | Commit new A through a transport wrapper which can drop one **answered** AS3 deployment reply after the request reaches the guest. The wrapper must never replay or drop dry-run/GET responses in this case. Record one send and the delivery classification. Reopen the original journal and settle only the original run via section 5. If task attribution proves committed and a complete receipt exists, revert once. If only `satisfied`, no ownership or inverse is proved; stop for separate named cleanup approval. | 1 deployment + at most 1 approved inverse |

A successful positive case needs a fresh attributable full readback before
its inverse, not just equal projected digests calculated from an old cached
view. If the real package does not produce the expected difference in a
positive case, record the observed paths and mark that acceptance row
unproved; do not manufacture a digest, alter the journal or substitute fixture
success. In the native-drift case, never use `accept_irreversible()` to make an
old inverse succeed.

## 4. Protected evidence and dependency gates

Before a protected live case, independently replay the fixture's missing
receipt, unknown-format receipt, unread observation, redacted declaration,
partition-only and legacy comparison tests. Those are synthetic evidence only.
Do not edit a live journal to mimic missing evidence. A plain 64-hex legacy
receipt can match only an exact complete old-style baseline; if envelope
metadata changed, hold it. An unknown prefix cannot prove an inverse. Do not
upgrade a legacy receipt by calculation from the current device state.

**Optional protected case P, separately booked within the two footprints:**
reuse A only after it has a proved absent declaration, partition and claim.
Here P labels the case, not a third partition. Use one local, disposable,
self-signed certificate and a generated private key, no listener, no real
credential, no external URLs and no shared objects. The AS3 schema uses class
`Certificate` with `certificate` (public PEM) and `privateKey` (versioned
secret token); keep the key only in the local secret resolver. Do not put an
actual key, encrypted form or resolver value in a declaration file, journal,
log or chat. The declaration is made locally from this shape after the booked
name is substituted; verify the exact package accepts the object and that the
preview makes only certificate/key objects in the booked A footprint before
committing. Do not add an application service if the package cannot make an unreferenced certificate.

```json
{
  "class": "ADC",
  "schemaVersion": "3.50.0",
  "WB134A_example": {
    "class": "Tenant",
    "A1": {
      "class": "Application",
      "certificate": {
        "class": "Certificate",
        "certificate": "PUBLIC_TEST_PEM_FROM_LOCAL_GENERATOR",
        "privateKey": {"secret": "wb134-test-key", "version": "1"}
      }
    }
  }
}
```

Count resolutions by token and version, not values. Commit only with the
approved private route; record whether the named read is protected (known
partition and lock, declaration withheld) and whether `readback` is absent.
Require no complete inverse proof for such an observation. A committed run with
no digest must refuse undo before comparison with `bigip.preview.changed`:
zero further dry runs and zero deploy sends, with independent protected A
state unchanged.
If the device returns an unclassified shape, or the proof is not genuinely
redacted, stop without claiming the protected case. Check locally that journal,
preview, read/error evidence and diagnostics contain no resolver value or
unencrypted/encrypted key data; report only pass/fail, never a secret hash.

The booking for P must also include explicit **named retirement of a disposable
protected tenant**, with known loss of its test key and certificate. The SDK
may flag retirement without a restorable declaration as irreversible. Only the
steward can authorise that exact fresh cleanup transaction and, if needed,
accept its reviewed irreversible effect; this is not approval of any inverse.
If cleanup is refused or incomplete, retain protected A and its journal under
hold, and ask the steward for a supported disposition. Never delete or reconstruct a
protected readback to force an inverse. Do not release a package or reset a
guest to hide this state.

If applicable constants or Common/Shared references differ, retain their
complete comparison evidence and stop any inverse with a change not known to
be harmless. Do not make a shared configuration change to test this negative
case without its own booking; the fixture proof that nested field names and
other envelope fields remain significant is not a live shared-reference test.

## 5. Held journals and recovery

The historical trace 59 journal is not available in the sanitised evidence.
The historical trace 61 did have a recorded digest; its target stayed equal
while root metadata changed. Do not infer the run ID, digest, body or cause of
trace 59, recreate its journal, or operate against the former tenant name.
Request btt through b00 to locate the exact historical journal locally, if it
still exists, and report only state, format/presence of readback, authority
match, pending attempts, and whether a complete named fresh read can be proved.
No device operation is granted by that request.

For every held run, stop new work on the affected authority/scope and record
the local original journal path, checksum/provenance of the retained copy,
authority, run/request/attempt IDs, exact binary and package revision, UTC,
status, task attribution and whether an operation may still be in flight.
Keep both the forward and any inverse run IDs. Do not copy raw data to the
work repository. Preserve the journal and its claims/locks; do not edit it,
clear the digest, remove attempt records, inject a new receipt, bypass the
reservation with a new journal, or create a new request to try the same action.

1. With the writer stopped, inspect the existing on-disk record and use
   `Run::status()` (journal only). If a record is `committed` but inverse
   readback is missing, old-and-changed, unknown or incomplete, record
   **committed, inverse held**. This is not an in-doubt forward submission.
   No automatic retry or receipt conversion. Exact same-state legacy evidence
   is eligible only after a new approved comparison under the same authority.
2. If the attempt may have been delivered, keep it under reservation. A
   journal `status` read does not contact the guest; `Run::outcome(&call)` and
   `Adaptor::recover(&call)` do and need an approved recovery window.
   Reopen the **same** journal and authority, using the same pinned code,
   package, transport guard and recorded request ID. Prefer the one scoped
   `run_for_request(request_id)?.outcome(&call)`; general adaptor recovery may
   drive other pending runs and is not in this booking. Inspect the returned
   status and matching AS3 task via the existing pinned management connection.
   Do not send a new deployment. Allow the SDK's own task/readback recovery
   checks and record one send total. Poll the board every 45–60 seconds while
   waiting; no overlapping recovery, write or busy-loop.
3. If the original task proves it committed the named tenant, check the
   independent partition set, target readback, native inventory and receipt.
   Only a committed outcome with matching evidence permits the reserved
   inverse; recovery of an inverse waits on that inverse's own durable run.
   If the task is missing but comparison reports `satisfied`, the state may
   be present (or absent for removal) but the run owns nothing. Its `revert`
   must refuse with `bigip.revert.not-owned`. Never treat satisfaction as
   attribution or silently adopt the state. If needed, separately book a
   reviewed adoption/retirement with the actual current owner and evidence.
4. If the run remains in doubt, if an unrelated partition disappeared, if
   relevant native readback is unknown, or if task attribution cannot settle,
   record **held** and stop. Leave the guest configuration, package, temporary
   files and journal intact; secure the reservation, report effects and any
   pending operations to b00 and ask for an explicit next decision. Time
   passing alone does not prove a task is safe to undo or to replay.
   `Run::stop()` before an effect can stop a run; after possible submission it
   only records a stop request. It cannot cancel an AS3 operation. The pinned
   `Unit::cannot_settle`/`Run::review`/`Run::close` manual closure path is for
   iApp/iApps LX, not AS3. Do not call it as an AS3 force-release procedure.

Neither a fixture digest nor a later successful deployment settles an older
run in doubt. If the original receipt or journal cannot be found, retain the
historical gate; the new live replay can qualify the corrected trace-61 case
only on its own evidence.

## 6. Local relay request before any booking

Ask b00 to route the following **source-only** questions to btt, without a
credential lookup or guest access:

- WB-134-REPLAY: at control `44f6a6f5` and the pins above, locate the historical
  AS3 live runner (trace 60/61) on igor3 and identify its exact source revision,
  entry point, feature/build command and safe local invocation prerequisites. Does
  it support named requests, separate durable journals, independent readback,
  exact deploy counters and a single dropped reply? If not, report the smallest
  runner adaptation required for the proposed cases. Relay only the source
  location and sanitised answer; the candidate does not include that runner.
- WB-134-PROTECTED: from the verified cached `f5-appsvcs-3.56.0-10` package/schema,
  confirm whether the proposed unreferenced `Certificate` is supported without
  a listener or shared object. If not known, leave P unbooked. No source or
  private key leaves the local relay.
- WB-134-HELD: trace 59's exact journal was unavailable. If a surviving local
  journal is located, identify its provenance and sanitised status as in section
  5. This is file retrieval only. Do not query or recover the guest. The decision
  it unblocks is whether a separate historical disposition is even reviewable;
  it cannot prove the corrected live candidate.
- WB-134-LAB1-ROLLBACK: provide the exact VM 213 rollback-point identity and
  whether it matches the fresh running/saved and package/service baseline, or
  state exactly what is missing. Identify the existing offline package install
  and restoration entry point and expected post-restore checks. No snapshot,
  package or device operation is granted by this request. This unlocks b00's
  separate preflight and package decision, not a live reservation.

The runner must be reviewed and can be exercised against canned responses or
fixtures before the steward releases any live action. A declaration accepted by
the offline Rust parser does not prove that the package will accept it.

## 7. Cleanup and evidence handoff

Complete or hold exactly one case before starting another. Use attributable
inverses and fresh reviewed named retirements in the reserved order, with a
strict pre-send recheck and independent post-write verification. Never run a
blanket tenant removal or a wildcard cleanup. The expected final state is
all booked scratch declarations, partitions, native objects and claims absent,
all pre-existing tenants and native/shared objects present and equal, no
unresolved task, lock, draft or journal, and no new traffic-bearing state.
Archive terminal journals; do not destroy them. AS3 temporary files are
reported by `run.temporary_files()`; do not delete any file held by an
unsettled run or shared with another request. A reason that a file remains is
evidence, not permission to delete it. Confirm the pre-booking isolation,
phone-home, role, package and service baseline and matching running/saved
configuration fingerprints. Any explicitly approved retained package state is
a change from the original baseline and must be reviewed before HA rebuild.
No configuration save or ConfigSync. If any cleanup check fails, leave a named hold with owner, rollback point, effects,
pending journals and the next steward decision. Release no guest back to the
pool until the steward checks cleanup or accepts the hold.

Return only a sanitised row for each case: case ID, exact control/package and
private catalogue digests, guest/build/role (no addresses or credentials),
request/run/attempt/task IDs as permitted or consistent local aliases, UTC,
read status/presence, receipt version/presence and non-secret digests,
partition set changes limited to booked names, normalised differing paths
(no protected field values), target/lock/dependency/native equality, blocker
code, send counts, expected versus actual outcome, cleanup/held status and
local evidence pointer. Retain raw traces, package/source members, detailed
configuration, journals, certificates/keys and checksum provenance exclusively
under the local extract directory. No raw material in the repo or thread.

The historical trace 61 and package corroboration support the design; they
are not replay results of the corrected revision. Return fixture, live,
installed and hosted results separately. The steward alone decides promotion
of the exact-build public records after the corrected live acceptance and
evidence review. No installation, hosted dispatch, promotion or guest booking
is implied here.
