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

// Client runs one binding request through the specified bigip-control-bridge executable.
type Client struct {
	// Executable is a path or program name. The zero value uses bigip-control-bridge.
	Executable string
}

// MonitorPolicy retains the managed mode, threshold and qualified monitor paths.
type MonitorPolicy struct {
	// Mode is inherit, disabled, all_of or at_least.
	Mode string `json:"mode"`
	// Minimum is the quorum for at_least.
	Minimum int `json:"minimum,omitempty"`
	// Monitors lists the qualified monitor paths.
	Monitors []string `json:"monitors,omitempty"`
}

// APIError describes a rejected versioned operation.
type APIError struct {
	Code    string `json:"code"`
	Message string `json:"message"`
}

// Error returns the machine-readable code followed by the diagnostic.
func (err *APIError) Error() string { return err.Code + ": " + err.Message }

// Invoke executes one operation and unmarshals its result into a pointer.
// It cancels the child process when ctx is cancelled. A rejected operation
// returns [APIError]; process and JSON errors are returned separately.
func (client Client) Invoke(ctx context.Context, operation string, input any, result any) error {
	executable := client.Executable
	if executable == "" {
		executable = "bigip-control-bridge"
	}
	request, err := json.Marshal(struct {
		Version   int    `json:"version"`
		Operation string `json:"operation"`
		Input     any    `json:"input"`
	}{1, operation, input})
	if err != nil {
		return err
	}
	cmd := exec.CommandContext(ctx, executable, "binding")
	cmd.Stdin = bytes.NewReader(request)
	data, err := cmd.Output()
	if err != nil {
		return fmt.Errorf("run BIG-IP binding: %w", err)
	}
	var response struct {
		Version int             `json:"version"`
		Result  json.RawMessage `json:"result"`
		Error   *APIError       `json:"error"`
	}
	if err := json.Unmarshal(data, &response); err != nil {
		return err
	}
	if response.Version != 1 || (len(response.Result) == 0) == (response.Error == nil) {
		return fmt.Errorf("invalid BIG-IP response envelope")
	}
	if response.Error != nil {
		return response.Error
	}
	return json.Unmarshal(response.Result, result)
}

// ParseMonitorPolicy parses a native monitor expression into its managed policy.
func (client Client) ParseMonitorPolicy(ctx context.Context, expression string) (MonitorPolicy, error) {
	var policy MonitorPolicy
	err := client.Invoke(ctx, "monitor_policy", expression, &policy)
	return policy, err
}
