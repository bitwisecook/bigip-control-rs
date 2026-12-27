# Client

[Go manual](index.md#api-reference)

```go
type Client struct {
	Executable string
}
```

The zero-value `Client` runs local operations through the linked BIG-IP library.
Leave the deprecated `Executable` field empty. The SDK refuses an executable
override.

## Invoke

```go
func (client Client) Invoke(ctx context.Context, operation string, input any, result any) error
```

`Invoke` runs one local operation and decodes the reply into the pointer
`result`. It checks `ctx` before and after the synchronous native call.
Cancellation cannot interrupt an operation that is already running. A
refused operation returns an `APIError`, which can be wrapped by a
`declared.DeclarationError`, `declared.DeclaredApplyError`,
`secret.SecretError` or `tmsh.TmshError`.

For connected changes with an admitted run, use the
[native adaptor recovery methods](errors-and-recovery.md#find-the-admitted-run).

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
	// Read a monitor rule with the linked native library.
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
