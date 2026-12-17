// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#cgo CFLAGS: -I${SRCDIR}/../../../c
#cgo LDFLAGS: -L${SRCDIR} -lbigip-control
#cgo linux LDFLAGS: -lpthread -ldl -lm
#include <stdlib.h>
#include "native.h"
*/
import "C"

import (
	"context"
	"errors"
	"fmt"
	"io"
	"math"
	"net/http"
	"runtime/cgo"
	"slices"
	"strings"
	"sync"
	"unsafe"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/library"
)

func init() { library.Invoke = invoke }

// call is the state of one operation.
type call struct {
	ctx       context.Context
	base      string
	transport http.RoundTripper
	failure   error
	panicked  any
}

func invoke(ctx context.Context, request []byte, base string, transport http.RoundTripper, verifies bool) ([]byte, error, error) {
	if err := ctx.Err(); err != nil {
		return nil, nil, err
	}
	state := &call{ctx: ctx, base: base, transport: transport}
	handle := cgo.NewHandle(state)
	defer handle.Delete()
	// The request can contain the value of a secret, so this makes only one copy.
	input := C.calloc(1, C.size_t(len(request)+1))
	defer C.free(input)
	copied := unsafe.Slice((*byte)(input), len(request))
	defer clear(copied)
	copy(copied, request)
	reply := C.bigip_go_invoke(C.uintptr_t(handle), (*C.char)(input), C.bool(verifies))
	defer C.bigip_parse_error_free(reply)
	if state.panicked != nil {
		panic(state.panicked)
	}
	if reply == nil {
		return nil, nil, errors.New("the library has a fault")
	}
	return []byte(C.GoString(reply)), state.failure, nil
}

//export bigipGoSend
func bigipGoSend(handle C.uintptr_t, request *C.bigip_rest_message, answer *C.bigip_rest_answer) (sent C.bool) {
	state := cgo.Handle(handle).Value().(*call)
	// A panic must not go through the frames of the library.
	defer func() {
		if value := recover(); value != nil {
			state.panicked, sent = value, false
		}
	}()
	if state.panicked != nil {
		return false
	}
	if err := state.send(request, answer); err != nil {
		state.failure = err
		return false
	}
	return true
}

func (state *call) send(message *C.bigip_rest_message, answer *C.bigip_rest_answer) error {
	if err := state.ctx.Err(); err != nil {
		return err
	}
	content := text(message.body)
	defer clear(content)
	request, err := state.request(message, content)
	if err != nil {
		return err
	}
	response, err := state.transport.RoundTrip(request)
	if err != nil {
		return err
	}
	if response == nil || response.Body == nil {
		return errors.New("the transport returned no response")
	}
	defer response.Body.Close()
	body, err := io.ReadAll(response.Body)
	if err != nil {
		return err
	}
	if response.StatusCode < 0 || response.StatusCode > math.MaxUint16 ||
		!C.bigip_rest_answer_set_status(answer, C.uint16_t(response.StatusCode)) {
		return fmt.Errorf("%d is not an HTTP status", response.StatusCode)
	}
	for name, values := range response.Header {
		for _, value := range values {
			if !addHeader(answer, name, value) {
				return errors.New("a header of the response is not correct")
			}
		}
	}
	C.bigip_rest_answer_add_body(answer, unsafe.Pointer(unsafe.SliceData(body)), C.size_t(len(body)))
	return nil
}

func (state *call) request(message *C.bigip_rest_message, content []byte) (*http.Request, error) {
	target := state.base + C.GoString(message.target)
	request, err := http.NewRequestWithContext(state.ctx, C.GoString(message.method), target, nil)
	if err != nil {
		return nil, err
	}
	for _, header := range unsafe.Slice(message.headers, int(message.header_count)) {
		request.Header.Add(string(text(header.name)), string(text(header.value)))
	}
	if len(content) != 0 {
		request.ContentLength = int64(len(content))
		// A transport uses this before RoundTrip returns, to send the request again.
		request.GetBody = func() (io.ReadCloser, error) { return &body{data: slices.Clone(content)}, nil }
		request.Body, _ = request.GetBody()
	}
	return request, nil
}

func text(bytes C.bigip_bytes) []byte {
	return C.GoBytes(unsafe.Pointer(bytes.data), C.int(bytes.length))
}

func addHeader(answer *C.bigip_rest_answer, name, value string) bool {
	if strings.ContainsRune(name+value, 0) {
		return false
	}
	nameText, valueText := C.CString(name), C.CString(value)
	defer C.free(unsafe.Pointer(nameText))
	defer C.free(unsafe.Pointer(valueText))
	return bool(C.bigip_rest_answer_add_header(answer, nameText, valueText))
}

// body is the body of a request. Close overwrites it. A transport can close it
// after RoundTrip returns, and in another goroutine.
type body struct {
	lock   sync.Mutex
	data   []byte
	next   int
	closed bool
}

func (body *body) Read(buffer []byte) (int, error) {
	body.lock.Lock()
	defer body.lock.Unlock()
	if body.closed {
		return 0, http.ErrBodyReadAfterClose
	}
	if body.next == len(body.data) {
		return 0, io.EOF
	}
	size := copy(buffer, body.data[body.next:])
	body.next += size
	return size, nil
}

func (body *body) Close() error {
	body.lock.Lock()
	defer body.lock.Unlock()
	clear(body.data)
	body.closed = true
	return nil
}

// Format writes the same text for each verb, and not the secret.
func (*body) Format(state fmt.State, _ rune) { _, _ = io.WriteString(state, "body(hidden)") }
