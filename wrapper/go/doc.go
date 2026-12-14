// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package bigip runs offline BIG-IP operations using bigip-control-bridge from PATH or
// a caller-selected executable. Import this module from a local Go module
// replacement and run go doc for the API. Calls accept contexts and cancel
// the child process when the context expires.
//
//	client := bigip.Client{}
//	policy, err := client.ParseMonitorPolicy(ctx, "min 1 of { /Common/tcp /Common/https }")
//
// The generic Invoke method accepts the input shapes in the parent README.
// Pass a result pointer. Protocol rejection returns *APIError.
package bigip
