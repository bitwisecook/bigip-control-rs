# MonitorPolicy

[Go manual](index.md#api-reference)

```go
type MonitorPolicy struct {
	Mode     string   `json:"mode"`
	Minimum  int      `json:"minimum,omitempty"`
	Monitors []string `json:"monitors,omitempty"`
}
```

MonitorPolicy is in the package `model`. It tells BIG-IP which monitors of a
pool must succeed. `Monitors` contains the full paths of the monitors.
`model.ParseMonitorPolicy` reads a policy from a tmsh expression.

See [monitor_policy](../../protocol/docs/monitor-policy.md#output) for each mode.
