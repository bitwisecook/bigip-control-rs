# APIError

[Go manual](index.md#api-reference)

```go
type APIError struct {
	Code    string `json:"code"`
	Message string `json:"message"`
}
```

APIError describes a rejected versioned operation.

## Error

```go
func (err *APIError) Error() string
```

Use the standard `errors.As` helper when handling a rejected operation.

Save as `main.go` in a module that imports the BIG-IP Go package.

```go
package main

import (
    "context"
    "errors"
    "log"

    bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

func main() {
    _, err := (bigip.Client{}).ParseMonitorPolicy(context.Background(), "min 2 of { /Common/tcp }")
    var rejection *bigip.APIError
    if errors.As(err, &rejection) {
        log.Print(rejection.Code, rejection.Message)
        return
    }
    log.Fatalf("expected a BIG-IP rejection, got %v", err)
}
```
