// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"os/exec"
)

// Client runs the bigip-control-bridge program. Each call starts one process.
// The zero value is ready for use.
type Client struct {
	// Executable is a path or a program name. If it is empty, the client runs
	// bigip-control-bridge from PATH.
	Executable string
}

// MonitorPolicy tells BIG-IP which monitors of a pool must succeed.
type MonitorPolicy struct {
	// Mode is inherit, disabled, all_of or at_least.
	Mode string `json:"mode"`
	// Minimum is the number of monitors that must succeed in mode at_least.
	Minimum int `json:"minimum,omitempty"`
	// Monitors are the full paths of the monitors.
	Monitors []string `json:"monitors,omitempty"`
}

// APIError is a request that the bridge rejected. Code is for programs and
// Message is for people.
type APIError struct {
	Code    string `json:"code"`
	Message string `json:"message"`
}

// Error returns the code and the message.
func (err *APIError) Error() string { return err.Code + ": " + err.Message }

// Invoke runs one operation and decodes its result into the pointer result. If
// ctx ends, the bridge process stops. A rejected operation returns an APIError,
// which can be in a [DeclarationError], a [DeclaredApplyError], a
// [SecretError] or a [TmshError]. Failures of the process and of JSON return other errors.
func (client Client) Invoke(ctx context.Context, operation string, input any, result any) error {
	executable := client.Executable
	if executable == "" {
		executable = "bigip-control-bridge"
	}
	request, err := encodeRequest(operation, input)
	if err != nil {
		return err
	}
	// The request can contain a password or the value of a secret.
	defer clear(request)
	cmd := exec.CommandContext(ctx, executable, "binding")
	cmd.Stdin = bytes.NewReader(request)
	data, err := cmd.Output()
	if err != nil {
		return fmt.Errorf("run BIG-IP binding: %w", err)
	}
	return decodeReply(data, result)
}

func encodeRequest(operation string, input any) ([]byte, error) {
	return json.Marshal(struct {
		Version   int    `json:"version"`
		Operation string `json:"operation"`
		Input     any    `json:"input"`
	}{1, operation, input})
}

func decodeReply(data []byte, result any) error {
	var response struct {
		Version int             `json:"version"`
		Result  json.RawMessage `json:"result"`
		Error   *struct {
			APIError
			Detail json.RawMessage `json:"detail"`
		} `json:"error"`
	}
	if err := json.Unmarshal(data, &response); err != nil {
		return err
	}
	if response.Version != 1 || (len(response.Result) == 0) == (response.Error == nil) {
		return fmt.Errorf("invalid BIG-IP response envelope")
	}
	if response.Error != nil {
		if err := secretWriteError(&response.Error.APIError, response.Error.Detail); err != nil {
			return err
		}
		if err := tmshChangeError(&response.Error.APIError, response.Error.Detail); err != nil {
			return err
		}
		return declaredError(&response.Error.APIError, response.Error.Detail)
	}
	return json.Unmarshal(response.Result, result)
}

// ParseMonitorPolicy reads a monitor expression in tmsh syntax.
func (client Client) ParseMonitorPolicy(ctx context.Context, expression string) (MonitorPolicy, error) {
	var policy MonitorPolicy
	err := client.Invoke(ctx, "monitor_policy", expression, &policy)
	return policy, err
}
