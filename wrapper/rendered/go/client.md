# Client

[Go manual](../go.md#api-reference)

```go
type Client struct {
	Executable string
}
```

Client runs one offline request through the specified bigip-control-bridge executable.

## Invoke

```go
func (client Client) Invoke(ctx context.Context, operation string, input any, result any) error
```

Invoke executes one operation and unmarshals its result into a pointer.

## ParseMonitorPolicy

```go
func (client Client) ParseMonitorPolicy(ctx context.Context, expression string) (MonitorPolicy, error)
```

ParseMonitorPolicy parses a native monitor expression into its managed policy.

## Example

```go
client := bigip.Client{}
policy, err := client.ParseMonitorPolicy(context.Background(), "/Common/tcp")
if err != nil {
    return err
}
fmt.Println(policy.Monitors)
```

The [typed operations](../go.md#typed-operations) accept native values.
Use [APIError](api-error.md) to inspect rejected requests.
