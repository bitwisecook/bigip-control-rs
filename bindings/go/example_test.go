// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip_test

import (
	"context"
	"errors"
	"fmt"

	"github.com/bitwisecook/bigip-control-rs/bindings/go"
)

func ExampleClient_ParseMonitorPolicy() {
	client := bigip.Client{}
	policy, err := client.ParseMonitorPolicy(context.Background(), "/Common/tcp")
	if err != nil {
		fmt.Println(err)
		return
	}
	fmt.Println(policy.Mode, policy.Monitors)
}

func ExampleAPIError() {
	var err error = &bigip.APIError{
		Code:    "invalid_request",
		Message: "expected a monitor expression",
	}
	var rejection *bigip.APIError
	if errors.As(err, &rejection) {
		fmt.Println(rejection.Code)
	}
	// Output: invalid_request
}
