# Change a program from `bigip-control-v5` to `bigip-control-v6`

The version v6 has no tag yet. This page collects what changes for a program on the
main branch.

## Python

These results are classes with typed attributes. In v5 they were dictionaries and lists.

| Result | Class in v6 |
| --- | --- |
| `Preview.changes`, `units`, `groups` | `PreviewChange`, `PreviewUnit` and `PreviewGroup` of `bigip_control.preview` |
| `Preview.irreversible`, `in_place`, `warnings` | `PreviewNotice` of `bigip_control.preview` |
| `Preview.requirements`, `preserved` | `Key` |
| `CommitOutcome.audit` | `CommitAudit` of `bigip_control.preview` |
| `Device.config_sync_group` and the ConfigSync methods of `Estate` and `EstateTransaction` | the classes of `bigip_control.config_sync` |
| `EstateStatus.closed` | `EstateClosure` of `bigip_control.estate`, with the time as a `datetime` |
| `Device.network_settings` | `DnsSettings` or `NtpSettings` of `bigip_control.baseline` |
| `Device.software_inventory` | `SoftwareInventory` of `bigip_control.baseline` |

Change a key to an attribute, and the new value of a change to `value`:

```python
# v5
change["path"] == ["description"] and change["edit"]["value"] == "checkout"
# v6
change.path == ("description",) and change.value == "checkout"
```

- `change.before` is a `FieldState`. Its `value` is the value before the change.
- `Preview.as_dict()` keeps its form.
- `Estate.audit_config_sync` takes one `ConfigSyncTarget`. In v5 it took the group, the
  peers and the expected commit.
- `preview_config_sync` and `apply_config_sync` take a `ConfigSyncIntent`.
  `sync_group` takes a `ConfigSyncTarget`.
- `network_baseline` takes `DnsSettings` or `NtpSettings`, for example
  `DnsSettings(search=("example.net",))`.

The [upgrade to v5](upgrade-to-v5.md) lists the changes before this version.
