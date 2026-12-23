// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#cgo CFLAGS: -I${SRCDIR} -I${SRCDIR}/../../../c
#cgo LDFLAGS: -L${SRCDIR} -lbigip-control
#cgo linux LDFLAGS: -lpthread -ldl -lm
#include <stdlib.h>
#include "callbacks.h"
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

// The codes of a wait that its call ended: a cancel, or the limit.
const (
	waitCancelled = "bigip.wait.cancelled"
	waitTimeout   = "bigip.wait.timeout"
)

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

// memory is C memory for the arguments of one call. The C call copies what it
// keeps, so a run that continues after the wait holds none of it.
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

// release runs each cleanup, then frees each block.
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
// checkABI tells whether the linked library is from the release of the headers.
var checkABI = sync.OnceValue(func() error { return abiError(C.BIGIP_ABI_VERSION) })

func abiError(version C.uint32_t) error {
	var problem *C.bigip_error
	if C.bigip_abi_check(version, &problem) != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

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

// callHandle is the bigip_call of one wait. The end of the context cancels it.
type callHandle struct {
	lock sync.Mutex
	ptr  *C.bigip_call
	stop func() bool
}

// newCall makes the call of a wait. The deadline of the context is its limit,
// and the end of the context cancels it, also before the wait starts.
func newCall(ctx context.Context) *callHandle {
	made := &callHandle{ptr: C.bigip_call_new(limit(ctx))}
	if ctx.Err() != nil {
		C.bigip_call_cancel(made.ptr)
	}
	made.stop = context.AfterFunc(ctx, made.cancel)
	return made
}

// cancel ends each wait that uses the call. It does nothing after free.
func (c *callHandle) cancel() {
	c.lock.Lock()
	defer c.lock.Unlock()
	if c.ptr != nil {
		C.bigip_call_cancel(c.ptr)
	}
}

// free frees the call after its wait returned. A cancel that runs now ends
// before the free.
func (c *callHandle) free() {
	c.stop()
	c.lock.Lock()
	defer c.lock.Unlock()
	C.bigip_call_free(c.ptr)
	c.ptr = nil
}

// waitCall is one wait of the library, with its call, or NULL. It writes its
// result to out and its error to problem, which are C memory.
type waitCall func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result

// wait runs one wait of the library on this goroutine. A context with no Done
// channel and no deadline gives NULL, so the work runs inline with no limit.
// Another context gets a call of its own: the deadline is the limit, and the
// end of the context cancels the call, so the C call returns at once. The C call
// never holds Go memory after it returns. The holds stay in use until then.
func wait(ctx context.Context, holds []*handle, args *memory, work waitCall) (unsafe.Pointer, error) {
	defer func() {
		args.release()
		for _, h := range holds {
			h.done()
		}
	}()
	if args.err != nil {
		return nil, args.err
	}
	slots := args.alloc(2 * unsafe.Sizeof(uintptr(0)))
	out := (*unsafe.Pointer)(slots)
	problem := (**C.bigip_error)(unsafe.Add(slots, unsafe.Sizeof(uintptr(0))))
	if _, hasDeadline := ctx.Deadline(); ctx.Done() == nil && !hasDeadline {
		if work(nil, out, problem) == C.BIGIP_SUCCEEDED {
			return *out, nil
		}
		return nil, failure(*problem)
	}
	waiting := newCall(ctx)
	result := work(waiting.ptr, out, problem)
	waiting.free()
	if result == C.BIGIP_SUCCEEDED {
		return *out, nil
	}
	return nil, ended(ctx, *problem)
}

// ended returns the error of a failed wait, and frees the C error. The end of
// the wait is a [*WaitError] with the error of the context; if the context has
// none yet, the limit gives context.DeadlineExceeded and a cancel gives
// context.Canceled.
func ended(ctx context.Context, problem *C.bigip_error) error {
	if problem == nil {
		return failure(problem)
	}
	var cause error
	switch C.GoString(C.bigip_error_code(problem)) {
	case waitTimeout:
		cause = context.DeadlineExceeded
	case waitCancelled:
		cause = context.Canceled
	default:
		return failure(problem)
	}
	if err := ctx.Err(); err != nil {
		cause = err
	}
	// The error lends its texts, so copy them before the free.
	waited := &WaitError{Run: goText(C.bigip_error_run(problem)), Delivery: goText(C.bigip_error_delivery(problem)), err: cause}
	C.bigip_error_free(problem)
	return waited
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
