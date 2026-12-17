// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package library connects the package transport to the optional package
// transport/native.
package library

import (
	"context"
	"net/http"
)

// Invoke runs one request of the binding protocol in this process. The library
// sends each HTTP request to the base URL through the transport, and sends a
// secret only if the transport verifies the appliance. The failure is the last
// error of the transport, which is not in the text of the reply.
//
// It is nil if the program does not import the package native.
var Invoke func(
	ctx context.Context, request []byte, base string, transport http.RoundTripper, verifies bool,
) (reply []byte, failure, err error)
