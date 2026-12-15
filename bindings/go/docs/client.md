# Client

[Go manual](index.md#api-reference)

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
package main

import (
	"context"
	"encoding/json"
	"log"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

func main() {
	policy, err := (bigip.Client{}).ParseMonitorPolicy(context.Background(), "/Common/tcp")
	if err != nil {
	    log.Fatal(err)
	}
	result := policy
	if err := json.NewEncoder(os.Stdout).Encode(result); err != nil {
		log.Fatal(err)
	}
}
```

The [typed operations](index.md#typed-operations) accept native values.
Use [APIError](api-error.md) to inspect rejected requests.
