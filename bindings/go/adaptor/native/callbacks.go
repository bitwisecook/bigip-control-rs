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
	"sync"
	"sync/atomic"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// registration is an exchange, a resolver or a credentials function of the
// program. A runtime/cgo.Handle holds it until the library frees its last copy.
type registration struct {
	exchange    transport.Exchange
	resolver    secret.SecretResolver
	credentials CredentialsFunc
}

// settlements counts the calls of an exchange, a resolver or a credentials
// function that settled. A test reads it.
var settlements atomic.Uint64

// liveCall is the request of the library during one call of an exchange. It is
// valid only while live is true.
type liveCall struct {
	lock    sync.Mutex
	live    bool
	message unsafe.Pointer
}

// calls holds the live call of each request that an exchange has now, so
// [FixtureDevice.Send] can answer it.
var calls sync.Map // *transport.Request -> *liveCall

func newExchange(exchange transport.Exchange, verifies bool) (*C.bigip_exchange, error) {
	held := cgo.NewHandle(&registration{exchange: exchange})
	made := C.bigip_go_exchange(C.uintptr_t(held))
	if made == nil {
		held.Delete()
		return nil, &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "the library refused the exchange"}
	}
	C.bigip_exchange_set_verifies_tls(made, C.bool(verifies))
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

func setCredentials(providers *C.bigip_providers, credentials CredentialsFunc) error {
	held := cgo.NewHandle(&registration{credentials: credentials})
	if !C.bigip_go_set_credentials(providers, C.uintptr_t(held)) {
		held.Delete()
		return &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "the providers refused the credentials function"}
	}
	return nil
}

type callbackError struct {
	native, cause error
}

func (err *callbackError) Error() string   { return err.native.Error() }
func (err *callbackError) Unwrap() []error { return []error{err.native, err.cause} }

type callbackResult[T any] struct {
	result T
	err    error
	ok     bool
}

// startCallback isolates a panic or Goexit from the frames of the native library.
func startCallback[T any](work func() (T, error)) <-chan callbackResult[T] {
	results := make(chan callbackResult[T], 1)
	go func() {
		outcome := callbackResult[T]{}
		defer func() {
			if !outcome.ok {
				_ = recover() // nil after runtime.Goexit
			}
			results <- outcome
		}()
		outcome.result, outcome.err = work()
		outcome.ok = true
	}()
	return results
}

// settle waits until one callback returns, panics or exits.
func settle[T any](work func() (T, error)) (result T, err error, ok bool) {
	outcome := <-startCallback(work)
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

//export bigipGoExchangeSend
func bigipGoExchangeSend(held C.uintptr_t, message *C.bigip_rest_message, answer *C.bigip_rest_answer) C.bool {
	registered := cgo.Handle(held).Value().(*registration)
	call := &liveCall{live: true, message: unsafe.Pointer(message)}
	body := bytesOf(message.body)
	// The body can hold the value of a secret.
	defer clear(body)
	request := &transport.Request{
		Method: goText(message.method), Target: goText(message.target), Header: http.Header{}, Body: body,
	}
	calls.Store(request, call)
	defer func() {
		calls.Delete(request)
		call.lock.Lock()
		call.live = false
		call.lock.Unlock()
	}()
	if message.header_count != 0 {
		for _, header := range unsafe.Slice(message.headers, int(message.header_count)) {
			request.Header.Add(string(bytesOf(header.name)), string(bytesOf(header.value)))
		}
	}
	response, err, ok := settle(func() (*transport.Response, error) {
		return registered.exchange.Send(context.Background(), request)
	})
	if !ok || err != nil || response == nil {
		return false
	}
	return C.bool(answerWith(answer, response))
}

func answerWith(answer *C.bigip_rest_answer, response *transport.Response) bool {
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

//export bigipGoCredentials
func bigipGoCredentials(held C.uintptr_t, authority, account *C.char, answer *C.bigip_secret_answer) C.bool {
	registered := cgo.Handle(held).Value().(*registration)
	server, user := goText(authority), goText(account)
	password, err, ok := settle(func() ([]byte, error) {
		return registered.credentials(context.Background(), server, user)
	})
	// The function gives the slice without a copy, so the library overwrites it.
	defer clear(password)
	if !ok || err != nil || len(password) == 0 {
		return false
	}
	return C.bigip_secret_answer_set(answer, unsafe.Pointer(unsafe.SliceData(password)), C.size_t(len(password)))
}
