# WB-134 standalone lab1 runner proposal

Offline-only, no lab reservation or package action. Source checkpoint base
`9db715761f89852e44c357c29f2b8f04f0d80b41542fc1f60272481fe73a4f0c`.
The held WB-134 SDK under test is `44f6a6f5269e87c1449d9a148e50c4f3c2d088e70337acb782027ba24fbadb60`;
it is not integrated into this base. Preserve the reviewed packet
[`fe3ce1e4`](https://github.com/bitwisecook/bigip-control-rs/blob/fe3ce1e4390fb9fee0d470bd4fc5772782dcbe6deaecf62845e8a050743a444e/fixtures/overlays/as3/live-replay.md).
No core or capability changes. Do not build or dispatch a live backend from
this proposal. The steward decides when the runner is eligible for a booking.

## Reproduce the exact synthetic candidate

The retained fixture-only installed wheel and native seed executable on igor3
are from WB-134-INSTALLED. The script verifies their hashes, the synthetic
exchange bridge and the original seed tree, then starts the named **synthetic**
seed test to create fresh journals in an isolated temporary directory. It
unpacks the exact wheel there (no installation, network, guest, credentials or
socket). The `Shop` and `Other` names in that fixture stand for the two booked
scratch footprints A and B. The held historical synthetic journal is preserved:
its extra in-doubt inverse is not a fresh forward seed. Do not remove it or edit
any of its receipts. The new synthetic test logs contain only states and counts.

```sh
python3 fixtures/wb134-runner/canned_replay.py \
  --fixture-evidence /tmp/bigip-wb134-installed.CiHjTX
```

Run against the locked, reviewed fixture artifacts only. Required exact hashes
are in the script. It calls the installed documented run/outcome/revert API on
copies of fresh Rust-seeded committed journals. The bridge checks one named
selective empty-tenant deploy, `persist: false`, exact lock and no other tenant
in the request. The accepted mutation counter and unchanged other tenant are
checked separately. The two stale cases return `bigip.preview.changed` with
zero inverse writes. A delivered inverse with dropped reply and unavailable
task lookup instead yields one mutation and an `in-doubt` attempt on reopen;
the runner does not call revert or issue another request to settle uncertainty.
The package policy checks synthetic **observations** in order; it cannot send,
install, uninstall, save or restore anything. This tests the policy, not actual
extension task or appliance behavior. The incoming lost-reply transport error
is the fixture's `bigip.driver.raised`, not a claim of a native lab error code.

The installed API does not expose fresh AS3 workload/compare constructors.
Native Rust is therefore needed for the eventual first deployment step. A
local runner must be reviewed and precisely built before live release; no
historic script, installed fixture overlay or wheel is authorized on a guest.

## Reviewed local source references (no raw source transfer)

The steward recorded B18-004 provenance on 2026-12-26 15:48 UTC and workflow
at 16:00 UTC. Historical source files remain local on igor3. Only sanitised
procedure facts are used here.

| File | SHA-256 |
| --- | --- |
| `as3inst.py` | `fef1d27c701348a8c9d31b7a3c24134faa2609eef0f38c48b1150f86d24b0475` |
| `g11.py` | `4987d24a502d1fdf524ac06b1c5269b6018b349ebe6f63f3483ce30609d3a995` |
| `labq_g.rs` | `f1f5828b53a92fb6cb7a3f35b8cfe2272ee233b54f86eef2f9e3eeb056f05821` |
| `labq_g.keep2.rs` | `279234295dda070da51e32328fef589d4c0f34c9d977ac4a3ade73bfa9376143` |

`as3inst.py` stages RPM bytes, passes the staged SHA-256 to a pinned SDK
extension transaction and uses an isolated SDK journal. `g11.py` drives named
deployments and GET comparisons against one tenant, with that retained journal
for recovery and inverse. `labq_g.rs` compares before committing, provides
explicit recover and undo, and reopens the existing journal. No reviewed
historic AS3-specific uninstall helper exists. Use the existing checked SDK
extension uninstall by exact installed identity; do not infer a helper or
execute those historical sources.

## Proposed ordered setup, inverse and restoration

This table is a review handoff, not a released command sequence. Each step
needs independent local evidence, exact scope and steward approval.

| Phase | Acceptance and stop point |
| --- | --- |
| Baseline and rollback | Match VM 213, BIG-IP 21.1.0.4/0.0.3, Active/Standalone; pinned cached Administrator HTTPS, isolated routes, phone-home off, no pending incompatible journal. Confirm fresh running AND saved configuration, exact service, package and provisioning inventory against an identified same-VM rollback point. Its match is unverified. Stop before staging if unknown. |
| Offline RPM staging | `f5-appsvcs-3.56.0-10.noarch.rpm`, SHA-256 `69a9779a724edb9705ec22eb466f39a34d8facbc2f92336ce4ec088296d3530d`; verify local bytes and staged digest, approved public package origin, exact target and journal. Do not allow guest internet, substitute a package or overwrite a pre-existing artifact. |
| Checked install | At the reviewed source interface, derive exact `PackageId` from the RPM identity (without `.rpm`), propose `Action::Install` through `Device::extension_package_with_digest` with the staged `Digest` and unique request ID. `load`, `preview`, check exact route/capability and reviewed device-wide irreversible effect; do not bypass the public gate. A separately approved record and operator effect consent are required. Attribute the one native install task to the durable original run; poll that task, never issue a retry on lost acknowledgement. |
| Verify install | Require complete `extension_packages` inventory and exact installed package identity, AS3 info 3.56.0 release 10, fresh non-AS3 baseline, no unexpected shared effects. Do not assume the native identity from the fixture's shorthand package name. Unknown task/package state holds the reservation and journal. |
| Named tenant runner | On exact candidate use reviewed `Device::as3_workload`, `compare`, `tenant_reviews`, `preview`, `commit`; preserve independent reads, named A/B footprint, separate writer journals and strict pre-send checks in B18-003. The native runner must bind exact guest/authority/build, only booked names, private exact deploy/remove/restore records and transport counts. No whole-declaration removal. |
| Inverse disposition | Reopen the original durable run; if committed and current proof matches, one named inverse, verify target partition and declaration absent and other tenant unchanged. Target drift, unknown/protected receipt, or unrelated native change refuse without a send. For a possibly submitted inverse hold the same run with no repeat. A later scoped recovery reads the original task/journal only and must be separately released. |
| Verified scratch cleanup | In reverse order of remaining reviewed scratch deployments, retire only named scratch tenants with fresh compare/receipt. After the A inverse, verify existing B independently, then retire B when approved; where both remain, retire B then A. Confirm both declarations, partitions, native objects and claims absent, no other-tenant effect, all relevant journals terminal. Verify complete clear block inventory; an unknown or surviving dependent block prohibits removal. No wildcard cleanup or force-close. |
| Checked uninstall | Get fresh exact installed `PackageId` from `Device::extension_packages`, not a guessed NVR or filename (proposed expected `f5-appsvcs-3.56.0-10.noarch`, verify actual exact identity). Distinct durable request, `Device::extension_package` with `Action::Uninstall` only for that package. Load/preview, exact private lab qualification and reviewed irreversible effect consent; explicit steward package approval. Count one native task, poll same attributed task. Verify final package/task disposition by independent fresh reads, complete clear block inventory and no pending journals. No historical uninstall script or raw RPM command. |
| Restore and stop | Verify original running and saved fingerprints, original package/service list, provisioning, standalone role, identity, isolation, phone-home and unchanged unrelated configuration; verify owned stage artifacts/temporary files by custody before any separately approved cleanup. If any mismatch or attribution is unknown, stop under named hold. A VM rollback requires separately named operation, matching point, reason and expected state; no rollback while work may still be in flight. No HA rebuild until b00 accepts verified standalone restoration. |

The synthetic package gate deliberately uses invented facts and abbreviated
package identity. It checks ordered install, settlement, cleanup and restoration
and refuses held/uncertain operations. It does **not** substitute for the live
complete block inventory, exact install/uninstall capability or VM baseline
predicate above. No protected unreferenced Certificate deployment has been
qualified: exact package schema support is structural only (historical 10c
insufficient), so retain the separate approval and retirement gate.

## Remaining booking gates

- b00 must verify the exact matching VM 213 rollback point, fresh running/saved
  baseline, current package/role/identity and supported restoration mechanism.
- btt must review the exact native lab1 executable/invocation, positive and
  negative capped sends, package extension task identity, full block inventory,
  approved exact private records, cookie/credential-free evidence and custody.
- The fixture and historical evidence cannot qualify a live device or authorize
  a public capability. No guest contact or package action occurred.
