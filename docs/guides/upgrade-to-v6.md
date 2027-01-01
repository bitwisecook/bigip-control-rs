# Change a program from `bigip-control-v5` to `bigip-control-v6`

This page tells what changes for a program.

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
