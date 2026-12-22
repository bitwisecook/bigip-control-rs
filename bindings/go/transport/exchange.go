// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package transport has the port for your own sender of iControl REST requests:
// an [Exchange], which native.Exchange of the package adaptor/native makes a
// connection of. The other connections are in that package.
package transport

import (
	"context"
	"fmt"
	"net/http"
)

// Exchange sends the iControl REST requests of the library with your HTTP
// client. It is an interface that you own: [ExchangeFunc] makes one from a
// function. Give it to the adaptor with native.Exchange, in the package
// adaptor/native.
//
// Send sends the request one time and gives the answer of the device, with any
// status. Preserve supplied Authorization and give each request a time limit.
// Keep requests at the configured origin without following redirects.
// An error says that there is no answer, so the result is not known. The
// library calls Send in a goroutine of its own for each request, and can call
// it from more than one goroutine at a time.
type Exchange interface {
	Send(ctx context.Context, request *Request) (*Response, error)
}

// ExchangeFunc is a function that is an [Exchange].
type ExchangeFunc func(ctx context.Context, request *Request) (*Response, error)

// Send calls the function.
func (send ExchangeFunc) Send(ctx context.Context, request *Request) (*Response, error) {
	return send(ctx, request)
}

// Request is one iControl REST request of the library. The body can contain the
// value of a secret: do not log it. The library overwrites the body after Send
// returns, so do not keep it.
type Request struct {
	// Method is the HTTP method, such as GET.
	Method string
	// Target is the path and the query, without the host.
	Target string
	// Header may carry protected Authorization during first contact. Send it
	// unchanged to the verified management origin and keep it out of logs.
	Header http.Header
	// Body is empty for a read.
	Body []byte
}

// String gives the method and target with protected headers and body omitted.
func (request Request) String() string {
	return fmt.Sprintf("Request{Method: %q, Target: %q}", request.Method, request.Target)
}

// GoString formats the same safe request description for %#v.
func (request Request) GoString() string { return request.String() }

// Response is the answer of the device.
type Response struct {
	// Status is the HTTP status, from 100 to 999.
	Status int
	Header http.Header
	Body   []byte
}

// String gives the status with protected headers and body omitted.
func (response Response) String() string { return fmt.Sprintf("Response{Status: %d}", response.Status) }

// GoString formats the same safe response description for %#v.
func (response Response) GoString() string { return response.String() }
