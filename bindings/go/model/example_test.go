// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package model_test

import (
	"context"
	"fmt"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func ExampleParseMonitorPolicy() {
	// The empty client finds the bigip-control-bridge program on PATH.
	client := bigip.Client{}

	// Read a monitor rule in the syntax of tmsh.
	policy, err := model.ParseMonitorPolicy(context.Background(), client, "/Common/tcp")
	if err != nil {
		fmt.Println(err)
		return
	}

	// Show the mode of the rule, and the monitors in it.
	fmt.Println(policy.Mode, policy.Monitors)
}
