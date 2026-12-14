# BIG-IP Go binding

[API and driver coverage](coverage.md) · [Preview and rehearse an estate](../layers/estate-deployment.md#go)

[Manual index](../README.md) · [Source](../go/doc.go)

Package bigip runs BIG-IP reads and offline operations using bigip-control-bridge from PATH or a caller-selected executable. Import this module from a local Go module replacement and run go doc for the API. Calls accept contexts and cancel the child process when the context expires.

```go
client := bigip.Client{}
policy, err := client.ParseMonitorPolicy(ctx, "min 1 of { /Common/tcp /Common/https }")
```

The generic Invoke method accepts the input shapes in the parent README. Pass a result pointer. Protocol rejection returns `*APIError`.

## Reference manuals

- [iControl REST routes and methods](tcl-reference/rest/index.html)
- [tmsh commands and topics](tcl-reference/tmsh/index.html)
- [Managed BIG-IP objects](tcl-reference/objects/index.html)
- [Adaptor and drivers](go/reference/adaptor/index.md)
- [Estate previews and transactions](go/reference/estate/index.md)
- [Application releases](go/reference/application/index.md)

## API reference

- [Client](go/client.md)
- [APIError](go/api-error.md)
- [MonitorPolicy](go/monitor-policy.md)

[Operations and error codes](protocol/README.md)

## Typed operations

| Client method | Input and output |
| --- | --- |
| `ParseMonitorPolicy` | Native expression to `MonitorPolicy`. |
| `PreviewEstate` | `EstateInput` to an ordered slice of `PreviewStep`. |
| `PlanApplication` | `Release` to `ApplicationPlan` and typed allocations. |
| `ReplayProfile` | `ReplayInput` to replay frames and counters. |
| `DisassembleProfile` | `BytecodeRecord` to instructions, source ranges and control flow. |

Use `go doc -all` for type fields and enum constants, or read the
[planning types](../go/planning.go) and [profiling types](../go/profiling.go).
Counters are `uint64`; nullable counters and source ranges use pointers.
