// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include <stdlib.h>
#include "callbacks.h"
*/
import "C"

import (
	"context"
	"errors"
	"net/http"
	"runtime/cgo"
	"strings"
	"sync/atomic"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

// registration is a driver or a resolver of the program. A runtime/cgo.Handle
// holds it until the library frees its last copy.
type registration struct {
	driver   Driver
	resolver secret.SecretResolver
}

// settlements counts the calls of a driver or a resolver that settled. A test
// reads it.
var settlements atomic.Uint64

func newDriver(driver Driver, verifies bool) (*C.bigip_rest_driver, error) {
	held := cgo.NewHandle(&registration{driver: driver})
	made := C.bigip_go_rest_driver(C.uintptr_t(held))
	if made == nil {
		held.Delete()
		return nil, &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "the library refused the driver"}
	}
	C.bigip_rest_driver_set_verifies_tls(made, C.bool(verifies))
	return made, nil
}

func newResolver(resolver secret.SecretResolver) (*C.bigip_secret_resolver, error) {
	held := cgo.NewHandle(&registration{resolver: resolver})
	made := C.bigip_go_secret_resolver(C.uintptr_t(held))
	if made == nil {
		held.Delete()
		return nil, &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "the library refused the resolver"}
	}
	return made, nil
}

// settle runs a callback of the program in a goroutine of its own, so a panic or
// runtime.Goexit never crosses the frames of the library. It settles one time:
// ok is false after a panic or a Goexit.
func settle[T any](work func() (T, error)) (result T, err error, ok bool) {
	type settled struct {
		result T
		err    error
		ok     bool
	}
	results := make(chan settled, 1)
	go func() {
		finished := false
		defer func() {
			if !finished {
				_ = recover() // nil after runtime.Goexit
				results <- settled{}
			}
		}()
		result, err := work()
		finished = true
		results <- settled{result, err, true}
	}()
	outcome := <-results
	settlements.Add(1)
	return outcome.result, outcome.err, outcome.ok
}

func bytesOf(bytes C.bigip_bytes) []byte {
	if bytes.length == 0 || bytes.data == nil {
		return nil
	}
	return C.GoBytes(unsafe.Pointer(bytes.data), C.int(bytes.length))
}

//export bigipGoHandleRelease
func bigipGoHandleRelease(held C.uintptr_t) { cgo.Handle(held).Delete() }

//export bigipGoDriverSend
func bigipGoDriverSend(held C.uintptr_t, message *C.bigip_rest_message, answer *C.bigip_rest_answer) C.bool {
	registered := cgo.Handle(held).Value().(*registration)
	call := &exchange{live: true, message: unsafe.Pointer(message), answer: unsafe.Pointer(answer)}
	defer func() {
		call.lock.Lock()
		call.live = false
		call.lock.Unlock()
	}()
	body := bytesOf(message.body)
	// The body can hold the value of a secret.
	defer clear(body)
	request := &Request{
		Method: goText(message.method), Target: goText(message.target), Header: http.Header{},
		Body: body, exchange: call,
	}
	if message.header_count != 0 {
		for _, header := range unsafe.Slice(message.headers, int(message.header_count)) {
			request.Header.Add(string(bytesOf(header.name)), string(bytesOf(header.value)))
		}
	}
	response, err, ok := settle(func() (*Response, error) {
		return registered.driver.Send(context.Background(), request)
	})
	if !ok || err != nil || response == nil {
		return false
	}
	if response.answered {
		return true
	}
	return C.bool(answerWith(answer, response))
}

func answerWith(answer *C.bigip_rest_answer, response *Response) bool {
	if response.Status < 100 || response.Status > 999 || !C.bigip_rest_answer_set_status(answer, C.uint16_t(response.Status)) {
		return false
	}
	for name, values := range response.Header {
		for _, value := range values {
			if strings.ContainsRune(name+value, 0) {
				return false
			}
			nameText, valueText := C.CString(name), C.CString(value)
			added := C.bigip_rest_answer_add_header(answer, nameText, valueText)
			C.free(unsafe.Pointer(nameText))
			C.free(unsafe.Pointer(valueText))
			if !added {
				return false
			}
		}
	}
	if len(response.Body) != 0 {
		return bool(C.bigip_rest_answer_add_body(answer, unsafe.Pointer(unsafe.SliceData(response.Body)), C.size_t(len(response.Body))))
	}
	return true
}

//export bigipGoResolverResolve
func bigipGoResolverResolve(held C.uintptr_t, lookup *C.bigip_secret_lookup, answer *C.bigip_secret_answer) C.bool {
	registered := cgo.Handle(held).Value().(*registration)
	wanted := secret.SecretLookup{
		Location: goText(lookup.location), Source: goText(lookup.source), Version: goText(lookup.version),
		Kind: goText(lookup.kind), Application: goText(lookup.application), Settings: map[string]string{},
	}
	if lookup.setting_count != 0 {
		for _, setting := range unsafe.Slice(lookup.settings, int(lookup.setting_count)) {
			wanted.Settings[goText(setting.name)] = goText(setting.value)
		}
	}
	data, err, ok := settle(func() ([]byte, error) {
		return registered.resolver.Resolve(context.Background(), wanted)
	})
	// The resolver gives the slice without a copy, so the library overwrites it.
	defer clear(data)
	switch {
	case !ok:
		return false
	case errors.Is(err, secret.ErrSecretNotFound):
		return true
	case err != nil, len(data) == 0:
		return false
	}
	return C.bigip_secret_answer_set(answer, unsafe.Pointer(unsafe.SliceData(data)), C.size_t(len(data)))
}
