# BIG-IP Tcl binding

[API and driver coverage](coverage.md) · [Preview and rehearse an estate](../layers/estate-deployment.md#tcl)

[Manual index](../README.md) · [Source](../tcl/bigip.man)

## Reference manuals

- [iControl REST routes and methods](tcl-reference/rest/index.html)
- [tmsh commands and topics](tcl-reference/tmsh/index.html)
- [Managed BIG-IP objects](tcl-reference/objects/index.html)
- [Adaptor and drivers](tcl-reference/adaptor/index.md)
- [Inspect an individual REST route](tcl-reference/adaptor/rest-inspect.md)
- [Estate previews and transactions](tcl-reference/estate/index.md)
- [Application releases](tcl-reference/application/index.md)

## Synopsis

- package require **Tcl 8.6**
- package require **bigip::binding 1.0**

- **::bigip::invoke** *request* ?*executable*?

## Description

Add the directory containing pkgIndex.tcl to auto_path. The package uses an installed bigip-control-bridge executable.

**::bigip::invoke** *request* ?*executable*?

Pass one JSON request string. The return value contains result or error. A failed process raises a Tcl error.

```tcl
lappend auto_path /path/to/wrapper/tcl
package require bigip::binding
set request {{"version":1,"operation":"monitor_policy","input":"/Common/tcp"}}
puts [::bigip::invoke $request]
```

## Typed operations

Install Tcllib for `json` and `json::write`. Typed commands return Tcl
dictionaries and lists and accept an optional final bridge executable path.

| Command | Input |
| --- | --- |
| [`::bigip::monitor_policy expression`](protocol/monitor-policy.md) | Native monitor expression. |
| [`::bigip::preview_estate input`](protocol/estate-preview.md) | Dict containing the manifest and optional observed list. |
| [`::bigip::plan_application release`](protocol/application-plan.md) | Release dict including the topology and rollout strategy. |
| [`::bigip::replay_profile capture`](protocol/profile-replay.md) | Capture dict with scope and log records. |
| [`::bigip::disassemble_profile record`](protocol/profile-disassemble.md) | Dict with bytecode, source and the command map. |

```tcl
package require bigip::binding
set policy [::bigip::monitor_policy {min 1 of { /Common/tcp /Common/https }}]
puts [dict get $policy minimum]

set capture [dict create virtual_path /Common/vs rule /Common/r event HTTP_REQUEST records ""]
set replay [::bigip::replay_profile $capture]
puts [dict get $replay frames]
```

Nested records use dicts. Collections use lists or dicts with named entries
as shown in the operation reference. Kind-specific `desired` and observation
`value` fields accept JSON fragments made with `json::write`. Typed commands
raise a Tcl error with `-errorcode {BIGIP code}` for protocol rejections.
Tcl integer arithmetic can work with large counters returned as decimal
strings.

The raw [`::bigip::invoke`](#synopsis) command only needs Tcl and the bridge.
