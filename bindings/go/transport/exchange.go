// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package transport

import (
	"context"
	"net/http"
)

// Exchange sends the iControl REST requests of the library with your HTTP
// client. It is an interface that you own: [ExchangeFunc] makes one from a
// function. Give it to the adaptor with native.Exchange, in the package
// adaptor/native.
//
// Send sends the request one time and gives the answer of the device, with any
// status. Add the credentials and a time limit, and do not follow a redirect.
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
	// Header has no credentials.
	Header http.Header
	// Body is empty for a read.
	Body []byte
}

// Response is the answer of the device.
type Response struct {
	// Status is the HTTP status, from 100 to 999.
	Status int
	Header http.Header
	Body   []byte
}
