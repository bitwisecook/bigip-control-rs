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
	client := bigip.Client{}
	policy, err := model.ParseMonitorPolicy(context.Background(), client, "/Common/tcp")
	if err != nil {
		fmt.Println(err)
		return
	}
	fmt.Println(policy.Mode, policy.Monitors)
}
