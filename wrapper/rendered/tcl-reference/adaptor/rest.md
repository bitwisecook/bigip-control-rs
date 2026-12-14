# Tcl iControl REST driver

[Tcl adaptor](index.md) · [REST method reference](../rest/index.html)

Create an `IControlRest` driver with `host`, `username` and `password`.
Optional fields are `port` (443), `verify_tls` (true) and
`timeout_seconds` (30). The connected writer is identified by its machine
ID or base MAC. Credentials reach the bridge on standard input.

```tcl
set driver [::bigip::IControlRest new [dict create host ltm.example.net username reader password $password]]
```

Pass the driver to [observe](observe.md) or
[Estate preview_with_drivers](../estate/preview-with-drivers.md).
The native REST transport keeps live writes disabled.
