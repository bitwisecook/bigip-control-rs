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
`APIError`, which can be in a `declared.DeclarationError`, a
`declared.DeclaredApplyError`, a `secret.SecretError` or a `tmsh.TmshError`. Failures of the process and of JSON return other errors.

If cancellation stops the bridge before a reply, check `ctx.Err()` for the
caller context. The process error cannot establish the operation's outcome on
BIG-IP. The [native adaptor](errors-and-recovery.md#find-the-admitted-run) has
its own context and run recovery contract.

## Functions of the layer packages

The functions of the other packages take a client after the context. For
example, `model.ParseMonitorPolicy` reads a monitor expression in tmsh syntax:

```go
func ParseMonitorPolicy(ctx context.Context, client bigip.Client, expression string) (MonitorPolicy, error)
```

## Example

```go
package main

import (
	"context"
	"encoding/json"
	"log"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func main() {
	// Read a monitor rule. The empty client finds the bridge program on PATH.
	policy, err := model.ParseMonitorPolicy(context.Background(), bigip.Client{}, "/Common/tcp")
	if err != nil {
		log.Fatal(err)
	}

	// Show the parts of the rule as JSON.
	if err := json.NewEncoder(os.Stdout).Encode(policy); err != nil {
		log.Fatal(err)
	}
}
```

The [typed operations](index.md#typed-operations) accept Go values. Use
[APIError](api-error.md) to examine a rejected request.
