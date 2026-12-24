# APIError

[Go manual](index.md#api-reference)

```go
type APIError struct {
	Code    string `json:"code"`
	Message string `json:"message"`
}
```

APIError is a request that the bridge rejected. `Code` is for programs and
`Message` is for people.

## Error

```go
func (err *APIError) Error() string
```

Error returns the code and the message.

Use `errors.As` from the standard library to find an `APIError`. Failures of the
process and of JSON return other errors.

Save this example as `main.go` in a module that imports the BIG-IP Go package.

```go
package main

import (
    "context"
    "errors"
    "log"

    bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
    "github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func main() {
    // This rule asks for two monitors and has only one, thus the library refuses it.
    _, err := model.ParseMonitorPolicy(context.Background(), bigip.Client{}, "min 2 of { /Common/tcp }")

    // Use the code in a program, and show the message to a person.
    var rejection *bigip.APIError
    if errors.As(err, &rejection) {
        log.Print(rejection.Code, rejection.Message)
        return
    }

    // Another error means that the bridge did not run.
    log.Fatalf("expected a BIG-IP rejection, got %v", err)
}
```
