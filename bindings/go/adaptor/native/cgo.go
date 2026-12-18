// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#cgo CFLAGS: -I${SRCDIR}/../../../c
#cgo LDFLAGS: -L${SRCDIR}/../../transport/native -lbigip-control
#cgo linux LDFLAGS: -lpthread -ldl -lm
#include <stdlib.h>
#include "front.h"
*/
import "C"

import (
	"context"
	"math"
	"strings"
	"sync"
	"time"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
)

// waitTimeout is the code of a wait that ended at the limit that this package
// gave from the deadline of the context.
const waitTimeout = "bigip.wait.timeout"

// handle is one object of the library. It counts its users: the owner, each
// handle that depends on it, and each call in progress. The last one frees the
// object, so Close during a call or a finaliser never frees memory in use.
type handle struct {
	lock   sync.Mutex
	ptr    unsafe.Pointer
	free   func(unsafe.Pointer)
	refs   int
	closed bool
}

func newHandle(ptr unsafe.Pointer, free func(unsafe.Pointer)) *handle {
	return &handle{ptr: ptr, free: free, refs: 1}
}

// use adds a user, and returns the object. It is false after Close.
func (h *handle) use() (unsafe.Pointer, bool) {
	h.lock.Lock()
	defer h.lock.Unlock()
	if h.closed || h.ptr == nil {
		return nil, false
	}
	h.refs++
	return h.ptr, true
}

// pointer returns the object for a user that already holds a reference.
func (h *handle) pointer() unsafe.Pointer {
	h.lock.Lock()
	defer h.lock.Unlock()
	return h.ptr
}

// done removes a user. The last one frees the object.
func (h *handle) done() {
	h.lock.Lock()
	h.refs--
	if h.refs > 0 || h.ptr == nil {
		h.lock.Unlock()
		return
	}
	ptr := h.ptr
	h.ptr = nil
	h.lock.Unlock()
	h.free(ptr)
}

// close removes the owner one time.
func (h *handle) close() {
	h.lock.Lock()
	if h.closed {
		h.lock.Unlock()
		return
	}
	h.closed = true
	h.lock.Unlock()
	h.done()
}

func closedError(what string) error {
	return &bigip.Error{Code: "bigip.go.closed", Class: bigip.ClassInvalid, Message: "the " + what + " is closed"}
}

func argumentError(message string) error {
	return &bigip.Error{Code: "bigip.go.argument", Class: bigip.ClassInvalid, Message: message}
}

// memory is C memory for the arguments of one call. A C call never holds Go
// memory after the Go call returns, so a wait that the context ends can go on.
type memory struct {
	blocks  []unsafe.Pointer
	cleanup []func()
	err     error
}

func (m *memory) alloc(size uintptr) unsafe.Pointer {
	if size == 0 {
		size = 1
	}
	block := C.calloc(1, C.size_t(size))
	if block == nil {
		panic("bigip: out of C memory")
	}
	m.blocks = append(m.blocks, block)
	return block
}

// text copies a string. A NUL byte is not valid, and the first one is kept as
// the error of the memory.
func (m *memory) text(text, what string) *C.char {
	if strings.IndexByte(text, 0) >= 0 {
		if m.err == nil {
			m.err = argumentError("the " + what + " has a NUL byte")
		}
		text = ""
	}
	copied := C.CString(text)
	m.blocks = append(m.blocks, unsafe.Pointer(copied))
	return copied
}

// optional copies a string, or gives NULL for an empty one.
func (m *memory) optional(text, what string) *C.char {
	if text == "" {
		return nil
	}
	return m.text(text, what)
}

// texts copies strings into an array.
func (m *memory) texts(texts []string, what string) **C.char {
	if len(texts) == 0 {
		return nil
	}
	array := unsafe.Slice((**C.char)(m.alloc(uintptr(len(texts))*unsafe.Sizeof((*C.char)(nil)))), len(texts))
	for index, text := range texts {
		array[index] = m.text(text, what)
	}
	return &array[0]
}

// data copies a value.
func (m *memory) data(value Value) C.bigip_data {
	var data C.bigip_data
	switch value.kind {
	case NullValue:
		data._type = C.BIGIP_DATA_NONE
	case TextValue:
		data._type, data.text = C.BIGIP_DATA_TEXT, m.text(value.text, "value")
	case AddressValue:
		data._type, data.text = C.BIGIP_DATA_ADDRESS, m.text(value.text, "value")
	case EndpointValue:
		data._type, data.text = C.BIGIP_DATA_ENDPOINT, m.text(value.text, "value")
	case IntegerValue:
		data._type, data.integer = C.BIGIP_DATA_INTEGER, C.int64_t(value.integer)
	case FlagValue:
		data._type, data.flag = C.BIGIP_DATA_FLAG, C.bool(value.flag)
	case ListValue:
		data._type, data.count = C.BIGIP_DATA_LIST, C.size_t(len(value.items))
		if len(value.items) != 0 {
			items := unsafe.Slice((*C.bigip_data)(m.alloc(uintptr(len(value.items))*C.sizeof_bigip_data)), len(value.items))
			for index, item := range value.items {
				if item.kind == NullValue || item.kind == PendingValue {
					m.fail("a list has no null and no pending value")
				}
				items[index] = m.data(item)
			}
			data.items = &items[0]
		}
	default:
		m.fail("a " + value.kind.String() + " value is not valid here")
	}
	return data
}

func (m *memory) fail(message string) {
	if m.err == nil {
		m.err = argumentError(message)
	}
}

// release frees each block, then runs each cleanup.
func (m *memory) release() {
	for _, cleanup := range m.cleanup {
		cleanup()
	}
	for _, block := range m.blocks {
		C.free(block)
	}
	m.blocks, m.cleanup = nil, nil
}

// failure returns the error of the taxonomy for a C error, and frees it.
func failure(problem *C.bigip_error) error {
	if problem == nil {
		return &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "the library failed without an error"}
	}
	defer C.bigip_error_free(problem)
	return wire.Failure([]byte(C.GoString(C.bigip_error_record(problem))))
}

// limit returns the remaining time of the context in milliseconds, or 0 for no
// limit.
func limit(ctx context.Context) C.uint32_t {
	deadline, ok := ctx.Deadline()
	if !ok {
		return 0
	}
	remaining := time.Until(deadline)
	if remaining <= 0 {
		return 1
	}
	ms := (remaining + time.Millisecond - 1) / time.Millisecond
	if ms > math.MaxUint32 {
		return 0
	}
	return C.uint32_t(ms)
}

// waitCall is one wait of the library. It writes its result to out and its
// error to problem, which are C memory.
type waitCall func(limit C.uint32_t, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result

// wait runs one wait of the library. The deadline of the context is the limit
// of the C wait. The end of the context also ends the wait: the C call then
// continues in its goroutine, with only C memory, and frees its result. The
// holds stay in use until the C call returns. run gives the run ID after the
// context ended the wait.
func wait(ctx context.Context, holds []*handle, args *memory, run func() string,
	drop func(unsafe.Pointer), call waitCall,
) (unsafe.Pointer, error) {
	finish := func() {
		args.release()
		for _, h := range holds {
			h.done()
		}
	}
	if args.err != nil {
		finish()
		return nil, args.err
	}
	if err := ctx.Err(); err != nil {
		finish()
		return nil, err
	}
	limit := limit(ctx)
	slots := args.alloc(2 * unsafe.Sizeof(uintptr(0)))
	out := (*unsafe.Pointer)(slots)
	problem := (**C.bigip_error)(unsafe.Add(slots, unsafe.Sizeof(uintptr(0))))
	type ended struct {
		ok      bool
		result  unsafe.Pointer
		problem *C.bigip_error
	}
	settle := func(ended ended) (unsafe.Pointer, error) {
		if ended.ok {
			return ended.result, nil
		}
		if ended.problem != nil && C.GoString(C.bigip_error_code(ended.problem)) == waitTimeout && limit != 0 {
			// The error lends the run ID, so copy it before the free.
			waited := &WaitError{Run: goText(C.bigip_error_run(ended.problem)), err: ctx.Err()}
			C.bigip_error_free(ended.problem)
			if waited.err == nil {
				waited.err = context.DeadlineExceeded
			}
			return nil, waited
		}
		return nil, failure(ended.problem)
	}
	runCall := func() ended {
		result := call(limit, out, problem)
		ended := ended{ok: result == C.BIGIP_SUCCEEDED, result: *out, problem: *problem}
		finish()
		return ended
	}
	if ctx.Done() == nil {
		return settle(runCall())
	}
	var lock sync.Mutex
	abandoned := false
	results := make(chan ended, 1)
	go func() {
		ended := runCall()
		lock.Lock()
		defer lock.Unlock()
		if !abandoned {
			results <- ended
			return
		}
		if ended.result != nil && drop != nil {
			drop(ended.result)
		}
		C.bigip_error_free(ended.problem)
	}()
	select {
	case ended := <-results:
		return settle(ended)
	case <-ctx.Done():
	}
	lock.Lock()
	select {
	case ended := <-results:
		lock.Unlock()
		return settle(ended)
	default:
	}
	abandoned = true
	lock.Unlock()
	waited := &WaitError{err: ctx.Err()}
	if run != nil {
		waited.Run = run()
	}
	return nil, waited
}

// value copies a C value.
func value(data *C.bigip_data) Value {
	switch data._type {
	case C.BIGIP_DATA_TEXT:
		return Text(C.GoString(data.text))
	case C.BIGIP_DATA_INTEGER:
		return Integer(int64(data.integer))
	case C.BIGIP_DATA_FLAG:
		return Flag(bool(data.flag))
	case C.BIGIP_DATA_ADDRESS:
		return Address(C.GoString(data.text))
	case C.BIGIP_DATA_ENDPOINT:
		return Endpoint(C.GoString(data.text))
	case C.BIGIP_DATA_LIST:
		list := Value{kind: ListValue}
		if data.text != nil {
			list.text = C.GoString(data.text)
		}
		if data.count != 0 && data.items != nil {
			for _, item := range unsafe.Slice(data.items, int(data.count)) {
				list.items = append(list.items, value(&item))
			}
		}
		return list
	}
	return Value{}
}

// goText copies a C string, or gives empty text for NULL.
func goText(text *C.char) string {
	if text == nil {
		return ""
	}
	return C.GoString(text)
}
