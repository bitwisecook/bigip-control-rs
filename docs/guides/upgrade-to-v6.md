# Change a program from `bigip-control-v5` to `bigip-control-v6`

This page tells what changes for a program. The tests of v6 use fixtures and simulated
devices. Nobody has run v6 on a real BIG-IP yet, so try it on a test device first.

## Every language

These fields give the objects that the owner has, by name. In v5 they gave a text, or
an error, and a program loaded the kind of these objects by itself.

| Kind | Fields |
| --- | --- |
| `ltm/virtual`, `net/route-domain` | `fw-active`, `fw-enforced-policy-rules`, `fw-staged-policy-rules`, `security-nat-rules` |
| `net/self` | `fw-active`, `fw-enforced-policy-rules`, `fw-staged-policy-rules` |
| `security/firewall/global-rules` | `active`, `enforced-policy-rules`, `staged-policy-rules` |
| `security/device/device-context` | `nat-rules` |
| `sys/file/apache-ssl-cert`, `sys/file/system-ssl-cert` | `bundle-certificates` |
| `wam/policy/nodes` | `proxy`, `proxy-override` |
| `wam/policy/nodes/invalidations` | `request` |

- Load the owner, and not the kind of these objects. A load of `net/self` has them.
- A program cannot change these objects. BIG-IP makes them, or, for a WAM policy node,
  no lab record proves the change.
- A saved configuration does not have them. The field is then the error
  `bigip.view.not-provided`.
- REST has each list of parts in a collection below its owner. If the reply does not
  have the collection, the field is the error `bigip.view.not-provided`. In v5 some of
  these lists were empty, such as `role-info` of `auth/remote-role`, also when the
  device had entries.

The destination of a monitor, such as `*:80`, is a `ProbeTarget` (`bigip_probe_target` in
C) with an address and a port. In v5 it was a text. An address that is not there is the one
of the member or the node that uses the monitor, and a port that is not there is the one of
the member. The text of BIG-IP is
still there: print the value, or read `text` in C and Tcl.

The commit of an estate stage has one change in its behaviour. The coordinator records a
decision before the first switch. After this decision, the time limit and the cancellation
of the call no longer stop the stage. In v5, a limit that passed between two switches was
a failed switch, and the release policy acted on it.

- A call can thus take longer than its limit, because it waits until each participant has
  an outcome. In Python, the wait ends at the limit and the stage goes on. Read it with
  `estate.status()`.
- Before the decision, the limit makes the stage abort, as in v5.

A field that a program sets on an object that the same transaction creates goes into the
creation. In v5 the preview refused it with `bigip.preview.absent`, so only the fields of the
`add` call had an effect. The setters that `add` gives in C++ and Ruby, and the typed edits of
Go, Java, Kotlin, Swift, Python and Tcl, now work for a new object.

## Python

- `AsyncAdaptor.run_for_request()` finds the run of a request ID.
- `tx.run` has the run after `prepare()`, also if the preparation fails.
- `Run.stop()`, `Prepared.stop()` and `PreparedEstate.stop()` refuse in a thread with a
  running asyncio loop, as the other blocking calls do.

## Rust

The method of each list of parts gives a `Result`, such as `pool.members()?`. In v5 it
gave an empty map if the source did not have the list, or if the load did not read it.

## C++

These methods give a struct that owns its data. In v5 they gave JSON as a
`std::string`. The method with `_json` at the end of its name still gives that text,
and the `parse()` of the struct reads it.

| Method | Result in v6 |
| --- | --- |
| `Device::statistics()` | `Statistics` |
| `Device::workload_status()` | `std::vector<ObjectStatus>` |
| `Device::onboarding_preview()` | `OnboardingPreview` |
| `Device::onboarding_changes()` | `OnboardingChanges` |
| `Estate::status()`, `close_stage()`, `PreparedEstate::stop()` | `StageStatus` |
| `Estate::recover()` | `std::vector<StageStatus>` |
| `EstateTransaction::workload_status()`, `recover_workload()` | `std::optional<StageStatus>` |
| `commit()`, `commit_approved_workload()` of a stage | `std::vector<StageOutcome>` |
| `EstateTransaction::preview()` | `StagePreview`, with a `Preview` for each device |
| `EstateTransaction::cohorts()` | `std::vector<StagePath>` |
| `EstateTransaction::sync_preview()` | `ConfigSyncEvidence` for each writer |
| `Estate::config_sync_preview()` | `ConfigSyncPreview` |
| `Estate::config_sync_apply()` | `ConfigSyncRecord` |
| `Estate::config_sync_status()` | `std::optional<ConfigSyncRecord>` |

- `config_sync_preview()` and `config_sync_apply()` take a `ConfigSyncIntent`, and
  `sync_group()` takes a `ConfigSyncTarget`. In v5 they took JSON.
- A program that includes `bigip/control.hpp` alone must also include
  `bigip/report.hpp` for the reports of a device. `bigip.hpp` includes both.
- A copy of a `Preview` is cheap. In v5 you could only move it.

- `RunStatus` has a new last member, `closed`.

These methods are new:

- `Device::config_sync_group()`, `first_contact()`, `baseline_readiness()`,
  `license_status()`, `dns_settings()`, `ntp_settings()` and `software_inventory()`
  read the state of a device.
- `Device::network_baseline()`, `provisioning()`, `software_install()`,
  `first_contact_password()`, `extension_install()`, `extension_upgrade()` and
  `extension_uninstall()` draft a change of the baseline.
- `Run::review()` and `Run::close()` end a run in doubt. `Outcome::audit()` gives the
  readback of a commit, and `Transaction::set_audit()` sets when there is one.
- `Transaction::find_run()` and `Adaptor::run_for_request()` find the run of a
  request ID.

## C

No function changes. [`bigip/report.h`](../../bindings/c/bigip/report.h) has a parser
for each of these reports, and gives it as a struct.
