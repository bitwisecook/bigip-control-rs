# Proposed LAB-27 DNS member-ratio acceptance

Status: PROPOSED, OFFLINE ONLY. **Provisioning is blocked: no matching
rollback point is verified for lab2 VM 214.** A separate steward release
and lab reservation are necessary for every device change in this proposal.
No capability is promoted. Do not execute this document as a runbook
without the release.

## Identity and decision

- Worker: b04; acceptance ID: B04-LAB27-GTM-RATIO-001.
- The owner called the follow-up LAB-127 ratio in the relay. The published
  board at the base uses LAB-127 for the WAF handoff. Keep this DNS case under
  its own ID and link it to LAB-27; do not overwrite that WAF evidence.
- Control base: `2e050eb6e5a60b82be33fb693f242d34c3403a8b1c15d7a8db944968029c7948`.
- Archive pin: `bigip-connections-v1.3`,
  `b4c1e34eb4df44e639d97070c4538a6cb7e2baa4f7d6027e1fb401fa881f39f2`.
- Object pin: `bigip-shared-object-v9`,
  `aaf98a535470c36b57d14c4b006c15e092d89f5dc73c91396b5e4010857d0e48`.
- Appliance: lab2, BIG-IP 21.1.0.4 build 0.0.3. Administrator, tmsh
  over the approved pinned SSH carrier. No REST write fallback.
- Decision: whether to propose adding only the following exact-build public
  record after independent review of live evidence.

| Property | Value |
| --- | --- |
| id | `gtm/pool/a#set-member-field@tmsh-transaction` |
| kind | `gtm/pool/a` |
| operation | `set-member-field` |
| driver | `tmsh` |
| route | `route:tmsh-transaction:1` |
| version | `21.1.0.4` |
| build | `0.0.3` |
| entry kind | `gtm/pool/a/members` |
| field | `ratio` (integer) |

The record exists in the historical catalogue at
`4e55d27289d85adbec63e6fed0c63f3147823c1798fcb9a8822e8aeb05aaaa82`
but is absent at the released control base. Its REST counterpart is public
and does not qualify tmsh. LAB-125 adds a new member with its initial ratio,
and changes the pool TTL; neither existing member's ratio is changed.
The 28-record audit skipped 11 DNS operations. Neither result qualifies this
single existing-member change. Keep all 11 records absent from the product
build during this case.

## Release and native prerequisites

The read-only LabRelay-007 result establishes the current reported baseline:
GTM/DNS is licensed, `sys provision gtm` has level `none`, `gtmd` is stopped,
and the GTM server and A-pool namespaces are unavailable. This is not an
empty inventory. Treat the scratch inventory as unknown until GTM is ready
and native inventory has been read successfully. The earlier label match
and syntax error are not evidence of absence.

Request an exclusive lab2 reservation for the module change and its possible
service restarts, native scratch creation and teardown, exactly one isolated
SDK capability case, and the reviewed rollback. Name the local operator and
the SDK Administrator account separately. Do not make a change on the peer,
rebuild HA, change trust, run ConfigSync, change failover or connect any guest
to the internet. Use the already approved isolated baseline, without adding
routes, provisioning a serving DNS listener or changing phone-home.

Before setup, the steward and local operator must record these observations
and approve a rollback point for the complete device state:

- Guest identity, build, active licence entitlement, all module allocation
  levels, resource availability and applicable service readiness.
- Device group, sync, network isolation and phone-home state; no change to
  the management path is in scope. The previous report was standalone;
  establish the current state again.
- Saved and running configuration baseline, any existing reservations,
  any pending journal and the recovery or restore method if provisioning
  changes more than the GTM allocation. Do not start with an unresolved
  conflicting operation or an unknown rollback state.
- The approved native and SDK admin access, strict host verification and
  audit visibility. Use existing credential access only. Record no secret.
- The native configuration inventory and comparison method, including
  objects that will be outside the scratch scope. Do not infer missing
  objects from a failed, partial or unavailable read.

### Mandatory rollback-point and fresh baseline gate

The btl2 review on 2026-12-26 found no currently verified matching rollback
point for lab2 VM 214. The historical point called `clean` has a prior
saved-configuration mismatch. The point called `clean-licensed` is on
owner-reserved VM 215, not on VM 214. Neither is an acceptable rollback
point for this case. A name, licence entitlement, same software build or
prior successful boot alone is not proof of a matching recoverable state.

Before requesting a provisioning reservation, request a separately approved
**read-only** eligibility comparison through b00 and btl2. No snapshot
restore, new snapshot, configuration save/load, service change or power
operation is part of this comparison. All raw configuration, snapshot
metadata and provenance remain on igor3. If the required evidence from a
candidate point is unavailable, record UNKNOWN rather than accessing or
restoring it without separate approval.

Capture a fresh pre-provisioning baseline B0 on VM 214 and compare it to
each proposed same-VM rollback point R0. Retain the capture UTC, source
identity and method, tool/SDK revision and completeness for each item.
Record the actual candidate ID and creation UTC, not just its display name.
Use this matrix as the acceptance record; fill in the two evidence
references and PASS, FAIL or UNKNOWN for every row before seeking release.

| Comparison | Fresh VM 214 baseline B0 | Candidate point R0 | Required match |
| --- | --- | --- | --- |
| Identity and provenance | VM ID, guest identity, image release/build and current disk identity | Same VM and disk lineage, exact point ID, creation time, recorded image/build and snapshot consistency | Attributable to VM 214 on 21.1.0.4/0.0.3; no point from another VM or unproved disk lineage |
| Running configuration | Complete native configuration projection, including base, module and partition scopes, with a reproducible manifest/digest | Complete recorded running configuration at the candidate point, captured with the same comparison method | Same canonical configuration, all reviewed fields and collection order; no unexplained omission or change |
| Saved configuration | Read-only complete path/content manifest with exact SHA-256 for the saved base and object configuration and all applicable partition/module configuration files | Recorded saved path/content manifest and exact SHA-256 from the candidate point | Same file set and each digest; no unexplained mismatch, including the historical saved-config mismatch |
| Running versus saved relationship | Compare equivalent configuration from both sides; list unsaved or unrepresented changes explicitly | Recorded equivalent comparison at the candidate point | Prove rollback preserves both independently. An unexplained unsaved change or unknown representation blocks this case |
| Provisioning, licence and services | Active module entitlement, every provision level, GTM `none`, gtmd stopped, management and native readiness | Recorded same-VM entitlement, allocation and relevant service state | Same required configuration and readiness; no newly unproved module or licence behaviour |
| Management and isolation | Management configuration, group membership/standalone state, routing/isolation and phone-home state | Corresponding recorded configuration and status at R0 | Same agreed configuration and isolation; no trust, route, HA or power change |
| Recovery boundary | Existing reservations, pending journals/fences and rollback owner; evidence that no conflicting operation is running | Candidate consistency and a documented method that restores the compared state within the approved boundary | No unresolved competing state; steward confirms the rollback method, authority and ownership |

Do not compare a hash of the running configuration text directly against a
hash of its saved-file representation. Compare like source with like source
across B0 and R0; reconcile running-to-saved differences by equivalent
configuration and record them. A raw saved-file digest difference is a
mismatch for this packet, not something to normalise away. For running
configuration, record any agreed canonicalisation of non-configuration
metadata before comparison; never mask a configurable field or a missing
scope. The actual manifest and configuration values stay local. The
handoff needs only the evidence pointers, comparison method, completeness,
verdict and a sanitised description of any difference.

All rows must be proved PASS and the steward must explicitly accept R0
as the recoverable rollback point. If no candidate is proved, remain
blocked. Creating a new attributable same-VM rollback point may be
proposed to the steward under a separate scope; it is not authorised by
this packet. Do not save an unsaved configuration to manufacture a match,
reuse the historic `clean` point despite the mismatch, or use VM 215.
No provisioning slot is requested while this gate is open.

At a later approved reservation, re-read the complete B0 comparison
before any provisioning request. If the VM, saved or running state,
allocation, recovery point, reservation or pending journal has changed,
stop and renew the comparison and steward approval. Record the verified
B0 and R0 pointers in the journal and acceptance evidence without raw
configuration values. B0 is the device rollback baseline; the later
scratch baseline S0 is separate and cannot substitute for B0.

The proposed GTM allocation is `minimum`, starting from and returning to
`none`. This is a proposed level, not a proof of guest readiness. The
steward must confirm that minimum is sufficient and can coexist with the
current allocation and the reviewed rollback point. Do not escalate to
nominal or dedicated, change another module or reset a guest if this fails.
Hold the reservation and ask for a revised scope.

The exact-base SDK exposes `ProvisionLevel::Minimum` and
`ProvisionLevel::None`, and the public checked provisioning route
`sys/provision#set-field` / `route:tmsh-provision:1` for this build.
That public record is not a new qualification of the GTM module.
The operator and steward must separately approve the provisioning carrier
and an identified writer, and record its transaction or native effect
apart from this case. Allow for the documented service interruption.
A successful provisioning request alone is not readiness. Require native
level `minimum`, running GTM service, usable management access, complete
successful reads of the GTM server and A-pool namespaces, and unchanged
non-target module levels before setup. If any observation is unknown, stop
and arrange the reviewed rollback.

## Isolated scratch configuration

Use an exclusive, uniquely named disposable partition, or a separately
approved existing scratch partition whose exact ownership and contents are
known. The final names, addresses and effective monitor behaviour must be
confirmed by btt and the steward after complete inventory. The following
names and addresses are documentation placeholders, not actual lab targets.

| Object | Proposed scratch identity and intent |
| --- | --- |
| DNS server | `/B04_GTM_RATIO/server`; a supported local test server with the required device/address attributes |
| Server virtuals | `/B04_GTM_RATIO/va` and `/B04_GTM_RATIO/vb`; distinct inert destinations in a bounded non-serving data path |
| A pool | `/B04_GTM_RATIO/answers`; no wide IP, published listener or serving use |
| Member A | `/B04_GTM_RATIO/server:/B04_GTM_RATIO/va`; order 0, explicit ratio 2 |
| Member B | `/B04_GTM_RATIO/server:/B04_GTM_RATIO/vb`; order 1, explicit ratio 7 |

Use only the approved isolated documentation-range destinations (for
example 192.0.2.10 and 192.0.2.11 on a test-only port). Confirm that no
route, monitor, application or external DNS service supplies a real serving
path. Do not alter unrelated objects to obtain these names or addresses.
Any additional dependency (such as a disposable data centre) is part of
the separately approved setup and teardown scope, not the SDK ratio test.
The setup is a native operation under the local operator's ownership, with
its own audit window. It does not qualify create/delete or other records.

Check both native and fresh SDK projections after setup: exact two member
identities, positions and explicit integer ratios; other configurable
member fields including enabled, monitor and description as observed;
complete pool fields, server and its two virtuals; no foreign member or
unowned prerequisite. Verify that the native and SDK projections agree.
A default, absent or unknown ratio is not the explicit starting value.
Keep a canonical comparison of writable configuration fields and their
ordering, and separately record changing runtime metadata. Do not compare
only the ratio and silently ignore a changed neighbouring field.
This is the scratch baseline S0.

## SDK prerequisites and negative control

Use clean, exact-base builds and the two exact pins above. Review
`catalogue/capabilities.toml`, the typed entry read in
`crates/control/src/model/gtm.rs` (`PoolAMember::ratio`) and the full
entry identity examples in `crates/adaptor/tests/entries.rs`.
Keep the historical public deny and the candidate data separate.
Build the stock public catalogue and the otherwise identical exact-build
test catalogue with **only** the candidate record above as its additional
capability. Use the approved private overlay mechanism. Record build and
overlay digests and prove the candidate is not in the stock product.
If any additional write qualification is necessary, stop and request a
separate reviewed scope; do not enable other missing records.

Use a distinct durable SDK journal and a unique request ID for each attempt.
Verify the expected member is named under its parent pool and the fresh
read protects the write. Draft one named-field change to member A only:
ratio 2 to 3. Use a single tmsh driver leaf. Preview must name the parent
kind, exact member and integer field, expect one logical change through
the requested route and an inverse returning to ratio 2. A whole-member
list replacement, pool-level change, REST fallback or other unit is a
scope error. Under the public build, the edit must not be qualified;
check that no SDK mutation is sent. The private overlay is a test
qualification only and cannot authorize a broader catalogue.

## Acceptance sequence

Separate the audit windows for setup, the deliberate native stale stimulus,
each SDK attempt, the inverse and native teardown. Count actual logical
mutating sends and attributable device transaction commits, not read calls,
carrier framing, or the local operator's fixture actions. Use the SDK send
trace and native audit together. Record all changed objects and the exact
route. Do not rely on an SDK outcome alone as proof.

| Phase | Intended result | Required SDK mutating sends / native commits |
| --- | --- | --- |
| 1. Stock product negative preview | Missing exact public record refuses the write; S0 stays unchanged | 0 / 0 |
| 2. Stale preview in test build | Preview A 2 to 3; separately approved native writer changes A to 4 before application. SDK refuses the stale preview with `bigip.preview.changed`; A remains 4, B and other fields stay as observed | 0 / 0 attributable to SDK |
| 3. Re-establish S0 | Local operator restores A to 2 in a separate native audit window; fresh native and SDK observations match all of S0. No inverse of the refused attempt | Native setup/cleanup count separate |
| 4. Positive test | Fresh private-build preview, approve, execute A 2 to 3. One committed native transaction, A is 3; B remains ratio 7, with unchanged identity, order and all non-target fields. Pool and server fields are unchanged. This is S1 | 1 / 1 |
| 5. Convergence | Fresh identical intent against S1 yields an empty preview; S1 stays unchanged. No write | 0 / 0 |
| 6. Inverse | Use the recorded inverse of phase 4, with fresh proof, same exact qualified route, target ratio 2. Read back the entire scratch configuration as S0. No neighbour or order changes | 1 / 1 |
| 7. Settlement | Reopen the scratch journal(s); prove the refused stale attempt was not sent, the positive and inverse attempts have terminal results and no pending write, lock or fence remains. Any recovery read is read-only unless separately scoped | 0 / 0 additional |

For each phase, compare the complete native before/after projection and
the SDK projection of the two members, parent pool and server. An unknown
or partially loaded object stops the case. Capture separate outcome and
send proof: a lost acknowledgement, unaccounted send or unmatched audit
entry means the case is inconclusive, even if a ratio matches. Do not
replay an uncertain write. Resolve with the steward before teardown.
The native stale stimulus is only a single change of the same scratch
member; it is not a second concurrent SDK transaction.

## Teardown and exact post-test provisioning

Stop any test process, and check the state of every scratch journal and
its reservation. Start native teardown only after the outcome of the last
possible write has been settled or after the steward approves the held
operation disposition and safe cleanup.

1. On still-provisioned GTM, verify S0 after the inverse; if any phase failed,
   record the reason, preserve evidence and use the reviewed recovery point
   under the steward's direction. Never delete an unknown or foreign object.
2. Remove only the test-owned pool and its member configuration, then the
   test virtuals/server and any owned extra dependencies, in dependency
   order. Remove the scratch partition only if this case made and owns it.
   Confirm native exact scratch absence in complete GTM inventory *before*
   withdrawing the module. Compare the rest of the readable GTM inventory
   against its post-provisioning pre-scratch baseline.
3. Return only GTM from the approved `minimum` allocation to the original
   level `none`, via the same separately approved provisioning and rollback
   boundary. Use a distinct attempt/receipt if it goes through the SDK.
   Wait for management and native services to settle and re-read all
   module levels. Verify the licence entitlement is unchanged, GTM is
   explicitly `none`, `gtmd` is stopped, and the GTM namespaces are
   unavailable, as at LabRelay-007. The last condition is a runtime
   observation, not proof of scratch absence; that proof belongs to step 2.
4. Repeat the B0 comparison after GTM returns to `none`: compare the
   complete running configuration against the B0 running projection and
   the complete saved path/content manifest against B0's saved manifest,
   including the separately recorded running-to-saved relationship.
   Verify non-target module levels, management readiness, group/standalone
   state, network isolation and phone-home state against B0. A missing
   scope, saved digest mismatch or unexplained configuration difference
   means rollback is not proved; it is not enough that GTM is `none`.
   Confirm no unexpected services, test objects, pending journals or
   reserved resources are left. If
   provisioning or cleanup fails or a state cannot be proved, retain the
   reservation and report precisely what is held. Only the steward releases
   the guest. No automatic reboot, snapshot revert, full config load or
   HA change is authorised by this proposal.

## Evidence and gate

The local operator places raw native readbacks, audit and SDK traces,
journals, build/overlay identities and provenance in the local-only
`~/src/bigip-extract` tree on igor3. The LabRelay-007 evidence is already
there under `extract-21.1.0.4/device-branch/` in
`labrelay-007-lab2-gtm-confirmation-2026-12-26.txt`.
Return only minimal sanitised evidence and its pointer to b00: control and
dependency SHAs, guest build/role, carrier and route, exact tested record,
phase results, separately attributable write counts, neighbour comparison,
stale refusal, inverse comparison, cleanup and post-test provisioning
confirmation. Also return the fresh B0 and attributable R0 evidence
pointers, complete comparison matrix, steward rollback approval, recheck
just before provisioning and post-test B0 comparison verdicts.
The current comparison is blocked, not passed: no matching VM 214 rollback
point is verified and no fresh B0 has been captured for this packet. No raw device output or credentials belong in this repository.

The steward should consider only the named record after the full packet
passes and independently reviews it per WB-031. Do not promote the other
ten DNS records, broaden to REST, qualify a different build, or treat a
provisioning or setup write as ratio evidence. Record any unmet prerequisite
and keep the exact capability gate open. All live execution and promotion
remain gated as of this offline checkpoint.
