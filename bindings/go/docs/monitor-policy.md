# MonitorPolicy

[Go manual](index.md#api-reference)

```go
type MonitorPolicy struct {
	Mode     string   `json:"mode"`
	Minimum  int      `json:"minimum,omitempty"`
	Monitors []string `json:"monitors,omitempty"`
}
```

MonitorPolicy tells BIG-IP which monitors of a pool must succeed. `Monitors`
contains the full paths of the monitors.

See [monitor_policy](../../protocol/docs/monitor-policy.md#output) for each mode.
