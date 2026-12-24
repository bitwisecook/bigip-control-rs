// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip_test

import (
	"errors"
	"fmt"

	"github.com/bitwisecook/bigip-control-rs/bindings/go"
)

func ExampleAPIError() {
	// This is the error of a call when the bridge program refuses the input.
	var err error = &bigip.APIError{
		Code:    "bigip.protocol.invalid-request",
		Message: "expected a monitor expression",
	}

	// Find the refusal in the error, and use its code to select what to do.
	var rejection *bigip.APIError
	if errors.As(err, &rejection) {
		fmt.Println(rejection.Code)
	}
	// Output: bigip.protocol.invalid-request
}
