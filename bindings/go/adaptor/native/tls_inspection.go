// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"io"
	"net/netip"
	"runtime/cgo"
	"strconv"
	"time"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

// TLSConnection describes the exact socket used for the verified handshake.
// Its application I/O is available for the duration of the inspection callback.
// Evidence and addresses remain usable after the callback returns.
type TLSConnection struct {
	Handshake TLSHandshakeObservation
	Local     netip.AddrPort
	Peer      netip.AddrPort

	requests chan<- tlsOperation
	closed   <-chan struct{}
}

type tlsInspection struct {
	inspect func(*TLSConnection) error
	err     error
}

type tlsOperation struct {
	call     func(C.uint64_t) error
	finished chan error
}

const tlsIOChunk = 64 * 1024

// InspectTLSHandshake verifies a fresh connection, runs inspect once, and
// closes the socket before returning. The timeout covers both handshake and
// inspection. Bound any external work using [TLSConnection.Remaining]. Join
// any work using the socket before returning from inspect.
//
// A callback error is returned unchanged. A panic or runtime.Goexit in the
// callback becomes a typed SDK error. Trust failures skip the callback.
// Successful return owns the same handshake evidence as the callback.
func InspectTLSHandshake(endpoint netip.AddrPort, options TLSHandshakeOptions, inspect func(*TLSConnection) error) (TLSHandshakeObservation, error) {
	if inspect == nil {
		return TLSHandshakeObservation{}, argumentError("a TLS inspection callback is required")
	}
	return performTLSHandshake(endpoint, options, &tlsInspection{inspect: inspect})
}

// Remaining returns the original TLS deadline's positive remaining duration,
// rounded down to whole milliseconds.
func (conn *TLSConnection) Remaining() (time.Duration, error) {
	var remaining C.uint64_t
	err := conn.onSocket(func(token C.uint64_t) error {
		var problem *C.bigip_error
		if C.bigip_tls_inspection_remaining_ms(token, &remaining, &problem) != C.BIGIP_SUCCEEDED {
			return failure(problem)
		}
		return nil
	})
	return time.Duration(remaining) * time.Millisecond, err
}

// Read reads decrypted data within the original deadline, up to 64 KiB.
func (conn *TLSConnection) Read(p []byte) (int, error) {
	var count C.size_t
	err := conn.onSocket(func(token C.uint64_t) error {
		if len(p) == 0 {
			return nil
		}
		var problem *C.bigip_error
		if C.bigip_tls_inspection_read(token, (*C.uint8_t)(unsafe.Pointer(&p[0])),
			C.size_t(min(len(p), tlsIOChunk)), &count, &problem) != C.BIGIP_SUCCEEDED {
			return failure(problem)
		}
		if count == 0 {
			return io.EOF
		}
		return nil
	})
	return int(count), err
}

// Write writes application data within the original deadline. A write error
// can occur after some data has reached the peer.
func (conn *TLSConnection) Write(p []byte) (int, error) {
	written := 0
	err := conn.onSocket(func(token C.uint64_t) error {
		for written < len(p) {
			chunk := p[written : written+min(tlsIOChunk, len(p)-written)]
			data := C.bigip_bytes{data: (*C.uint8_t)(unsafe.Pointer(&chunk[0])), length: C.size_t(len(chunk))}
			var count C.size_t
			var problem *C.bigip_error
			if C.bigip_tls_inspection_write(token, data, &count, &problem) != C.BIGIP_SUCCEEDED {
				return failure(problem)
			}
			if count == 0 {
				return io.ErrShortWrite
			}
			written += int(count)
		}
		return nil
	})
	return written, err
}

// Flush sends any buffered TLS output within the original deadline.
func (conn *TLSConnection) Flush() error {
	return conn.onSocket(func(token C.uint64_t) error {
		var problem *C.bigip_error
		if C.bigip_tls_inspection_flush(token, &problem) != C.BIGIP_SUCCEEDED {
			return failure(problem)
		}
		return nil
	})
}

func (conn *TLSConnection) onSocket(call func(C.uint64_t) error) error {
	if conn == nil || conn.closed == nil {
		return io.ErrClosedPipe
	}
	request := tlsOperation{call: call, finished: make(chan error, 1)}
	select {
	case <-conn.closed:
		return io.ErrClosedPipe
	case conn.requests <- request:
		return <-request.finished
	}
}

func tlsInspectionFault(message string) error {
	return &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: message}
}

func tlsSocketEndpoint(raw C.bigip_tls_socket_endpoint) (netip.AddrPort, error) {
	ip, err := netip.ParseAddr(C.GoString(raw.ip))
	if err != nil || raw.port == 0 || (raw.scope_id != 0 && !ip.Is6()) {
		return netip.AddrPort{}, tlsInspectionFault("invalid native TLS socket address")
	}
	if raw.scope_id != 0 {
		ip = ip.WithZone(strconv.FormatUint(uint64(raw.scope_id), 10))
	}
	return netip.AddrPortFrom(ip, uint16(raw.port)), nil
}

//export bigipGoInspectTLS
func bigipGoInspectTLS(held C.uintptr_t, token C.uint64_t, summary *C.bigip_tls_inspection_summary) C.bool {
	inspection := cgo.Handle(held).Value().(*tlsInspection)
	local, localErr := tlsSocketEndpoint(summary.local)
	peer, peerErr := tlsSocketEndpoint(summary.peer)
	handshake, handshakeErr := tlsHandshakeObservation(summary.handshake)
	for _, err := range []error{localErr, peerErr, handshakeErr} {
		if err != nil {
			inspection.err = err
			return false
		}
	}

	requests := make(chan tlsOperation)
	closed := make(chan struct{})
	done := make(chan error, 1)
	conn := &TLSConnection{Handshake: handshake, Local: local, Peer: peer, requests: requests, closed: closed}
	// The callback can panic or call Goexit. Keep it off the C stack, and service
	// all socket operations on the original callback thread that owns the token.
	go func() {
		result := tlsInspectionFault("the TLS inspection callback did not return")
		defer func() {
			_ = recover()
			close(closed)
			done <- result
		}()
		result = inspection.inspect(conn)
	}()
	for {
		select {
		case inspection.err = <-done:
			return C.bool(inspection.err == nil)
		case request := <-requests:
			select {
			case <-closed:
				request.finished <- io.ErrClosedPipe
			default:
				request.finished <- request.call(token)
			}
		}
	}
}
