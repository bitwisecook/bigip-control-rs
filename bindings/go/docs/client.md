# Client

[Go manual](index.md#api-reference)

```go
type Client struct {
	Executable string
}
```

Client runs the bigip-control-bridge program. Each call starts one process. If
`Executable` is empty, the client runs `bigip-control-bridge` from PATH. The
zero value is ready for use.

## Invoke

```go
func (client Client) Invoke(ctx context.Context, operation string, input any, result any) error
```

Invoke runs one operation and decodes its result into the pointer `result`. If
`ctx` ends, the bridge process stops. A rejected operation returns an
`APIError`, which can be in a `DeclarationError`, a `DeclaredApplyError` or a
`SecretError`. Failures of the process and of JSON return other errors.

## ParseMonitorPolicy

```go
func (client Client) ParseMonitorPolicy(ctx context.Context, expression string) (MonitorPolicy, error)
```

ParseMonitorPolicy reads a monitor expression in tmsh syntax.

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

The [typed operations](index.md#typed-operations) accept Go values. Use
[APIError](api-error.md) to examine a rejected request.
