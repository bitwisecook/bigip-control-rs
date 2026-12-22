// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"os/exec"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
)

// Client runs the bigip-control-bridge program. Each call starts one process.
// The zero value is ready for use.
type Client struct {
	// Executable is a path or a program name. If it is empty, the client runs
	// bigip-control-bridge from PATH.
	Executable string
}

// APIError is a request that the bridge rejected. Message is for people.
// It unwraps to the error of the taxonomy, so errors.Is(err, ErrDenied) and
// [Retryable] work on it.
type APIError struct {
	// Code is the namespaced code of the taxonomy, such as bigip.read.failed.
	Code    string
	Message string
	// Record is the whole error as the bridge gave it, or nil.
	Record json.RawMessage

	err error
}

// Error returns the code and the message.
func (err *APIError) Error() string { return err.Code + ": " + err.Message }

// Unwrap returns the error of the taxonomy, from the record of the bridge.
func (err *APIError) Unwrap() error { return err.err }

// Invoke runs one operation and decodes its result into the pointer result. If
// ctx ends, the bridge process stops. A rejected operation returns an APIError,
// which can be in a declared.DeclarationError, a declared.DeclaredApplyError, a
// secret.SecretError or a tmsh.TmshError. Failures of the process and of JSON
// return other errors.
func (client Client) Invoke(ctx context.Context, operation string, input any, result any) error {
	executable := client.Executable
	if executable == "" {
		executable = "bigip-control-bridge"
	}
	request, err := encodeRequest(operation, input)
	if err != nil {
		return err
	}
	cmd := exec.CommandContext(ctx, executable, "binding")
	cmd.Stdin = bytes.NewReader(request)
	data, err := cmd.Output()
	if err != nil {
		return fmt.Errorf("run BIG-IP binding: %w", err)
	}
	return decodeReply(data, result)
}

// encodeRequest writes the request to the library.
func encodeRequest(operation string, input any) ([]byte, error) {
	return json.Marshal(struct {
		Version   int    `json:"version"`
		Operation string `json:"operation"`
		Input     any    `json:"input"`
	}{1, operation, input})
}

// init gives the request and the reply to the packages of the layers.
func init() {
	wire.Encode, wire.Decode = encodeRequest, decodeReply
}

func decodeReply(data []byte, result any) error {
	var response struct {
		Version int             `json:"version"`
		Result  json.RawMessage `json:"result"`
		Error   json.RawMessage `json:"error"`
	}
	if err := json.Unmarshal(data, &response); err != nil {
		return err
	}
	rejected := len(response.Error) > 0 && string(response.Error) != "null"
	if response.Version != 1 || (len(response.Result) == 0) == !rejected {
		return fmt.Errorf("invalid BIG-IP response envelope")
	}
	if rejected {
		var fields struct {
			Code    string          `json:"code"`
			Message string          `json:"message"`
			Detail  json.RawMessage `json:"detail"`
		}
		if err := json.Unmarshal(response.Error, &fields); err != nil {
			return err
		}
		apiError := &APIError{
			Code: fields.Code, Message: fields.Message,
			Record: append(json.RawMessage(nil), response.Error...), err: decodeError(response.Error),
		}
		return failure(apiError, fields.Detail)
	}
	return json.Unmarshal(response.Result, result)
}

// failure returns the error for a rejected operation. The package of a layer
// that sends a detail turns it into its own error type.
func failure(rejected *APIError, detail json.RawMessage) error {
	if wire.TmshFailure != nil {
		if err := wire.TmshFailure(rejected, detail); err != nil {
			return err
		}
	}
	if len(detail) == 0 || wire.DeclaredFailure == nil {
		return rejected
	}
	return wire.DeclaredFailure(rejected, detail)
}
