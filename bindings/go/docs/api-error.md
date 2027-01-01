# Inspect a native operation refusal in Go

<a id="apierror"></a>

`APIError` reports a refusal from the native library in its protocol reply.
Use `errors.As` to find the rejection and `errors.Is` to handle its
[taxonomy](../../../docs/design/errors.md#one-taxonomy). A failure to
start the process, cancellation before a reply, or a failure to decode the
response can return other errors. A process error carries no structured
delivery evidence. See [Client.Invoke](client.md#invoke) for its context
behaviour.

[Client](client.md#invoke) ·
[Protocol reply](../../protocol/docs/README.md#errors) ·
[Native Go APIError](../../../go-api/APIError.html)

<a id="error"></a>

## Read the error fields

| Field | Use |
| --- | --- |
| `Code` | Stable code for program decisions and diagnostics. |
| `Message` | Message for a person. Keep it separate from control flow. |
| `Record` | Raw JSON copy of the structured error. It can contain additional evidence. |

[`Error()`](../../../go-api/APIError.html#Error) formats the code and message.
[`Unwrap()`](../../../go-api/APIError.html#Unwrap) exposes the structured
error. Use a class sentinel such as `bigip.ErrInvalid` with `errors.Is`.
Use `bigip.Retryable` to check the retry advice on the same error.
For a native transaction in doubt, see [Errors and recovery](errors-and-recovery.md).

## Inspect a refused monitor rule

Save this program as `main.go` in a module that imports the BIG-IP Go package.
With the native Go SDK installed, run `go run main.go`. The library
validates a monitor expression locally. The rule asks for two monitors but
contains one.

<a id="monitor-policy-rejection"></a>

```go
package main

import (
    "context"
    "errors"
    "fmt"
    "log"

    bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
    "github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func main() {
    // This rule needs two monitors and has only one, so the library refuses it.
    _, err := model.ParseMonitorPolicy(context.Background(), bigip.Client{}, "min 2 of { /Common/tcp }")

    var rejection *bigip.APIError
    if !errors.As(err, &rejection) || !errors.Is(err, bigip.ErrInvalid) {
        log.Fatalf("expected an invalid monitor rule, got %v", err)
    }
    // The code is the same in each language. Another try of the same rule gives the same error.
    fmt.Printf("%s, retryable=%t\n", rejection.Code, bigip.Retryable(err))
}
```

The program prints `bigip.protocol.invalid-request, retryable=false`.
