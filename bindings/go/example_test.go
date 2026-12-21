// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip_test

import (
	"errors"
	"fmt"

	"github.com/bitwisecook/bigip-control-rs/bindings/go"
)

func ExampleAPIError() {
	var err error = &bigip.APIError{
		Code:    "bigip.protocol.invalid-request",
		Message: "expected a monitor expression",
	}
	var rejection *bigip.APIError
	if errors.As(err, &rejection) {
		fmt.Println(rejection.Code)
	}
	// Output: bigip.protocol.invalid-request
}
