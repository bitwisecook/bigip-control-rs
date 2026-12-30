// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"context"
	"encoding/hex"
	"errors"
	"io"
	"runtime/cgo"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

// RRDArchiveProvider uses one authenticated, qualified snapshot route. Copy
// must establish consistency, enforce the request's byte limit on the opened
// canonical source, and stop on context cancellation or a writer error.
type RRDArchiveProvider interface {
	Origin(context.Context) (profile.RRDOrigin, error)
	Copy(context.Context, profile.RRDOrigin, profile.RRDArchiveRequest, io.Writer) (profile.RRDReceipt, error)
}

// RRDArchive reads the original database bytes through a qualified provider.
// The SDK verifies authority, member, build, boot, bounds and receipt before
// returning data. The context can cancel the wait and close the writer. The
// provider should honour it to stop its own I/O.
func (device *Device) RRDArchive(ctx context.Context, expected profile.RRDOrigin,
	request profile.RRDArchiveRequest, provider RRDArchiveProvider,
) (profile.RRDArchive, error) {
	if provider == nil || request.MaxBytes <= 0 {
		return profile.RRDArchive{}, argumentError("RRD archive requires a provider and a positive byte limit")
	}
	ptr, ok := device.h.use()
	if !ok {
		return profile.RRDArchive{}, closedError("device")
	}
	args := &memory{}
	input := (*C.bigip_rrd_origin)(args.alloc(C.sizeof_bigip_rrd_origin))
	*input = cRRDOrigin(args, expected)
	registration := &rrdRegistration{ctx: ctx, provider: provider}
	held := cgo.NewHandle(registration)
	defer held.Delete()

	handle, err := wait(ctx, []*handle{device.h}, args, func(call *C.bigip_call, out *unsafe.Pointer,
		problem **C.bigip_error,
	) C.bigip_result {
		registration.call = call
		defer func() { registration.call = nil }()
		return C.bigip_go_rrd_archive((*C.bigip_device)(ptr), input, C.bigip_rrd_dataset(request.Dataset),
			C.size_t(request.MaxBytes), C.uintptr_t(held), call, (**C.bigip_rrd_archive)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		var problem *bigip.Error
		if registration.err != nil && errors.As(err, &problem) && problem.Code == "bigip.rrd.archive-provider" {
			err = &rrdProviderError{native: err, cause: registration.err}
		}
		return profile.RRDArchive{}, err
	}
	archive := (*C.bigip_rrd_archive)(handle)
	defer C.bigip_rrd_archive_free(archive)
	return copyRRDArchive(archive, request.MaxBytes)
}

type rrdProviderError struct {
	native, cause error
}

func (err *rrdProviderError) Error() string   { return err.native.Error() }
func (err *rrdProviderError) Unwrap() []error { return []error{err.native, err.cause} }

type rrdRegistration struct {
	ctx      context.Context
	provider RRDArchiveProvider
	call     *C.bigip_call
	err      error
}

// All calls into Rust use the C callback thread. The provider goroutine only
// has owned Go values and a bounded relay. It cannot keep a native pointer.
func (r *rrdRegistration) interrupted() bool {
	if r.ctx.Err() == nil {
		return false
	}
	C.bigip_call_cancel(r.call)
	return true
}

func copyRRDArchive(archive *C.bigip_rrd_archive, maxBytes int) (profile.RRDArchive, error) {
	badArchive := &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "invalid native RRD archive"}
	var info C.bigip_rrd_receipt
	if !C.bigip_rrd_archive_receipt(archive, &info) {
		return profile.RRDArchive{}, badArchive
	}
	raw := C.bigip_rrd_archive_bytes(archive)
	if raw.data == nil || raw.length == 0 || raw.length != info.length || raw.length > C.size_t(maxBytes) {
		return profile.RRDArchive{}, badArchive
	}
	result := profile.RRDArchive{Receipt: profile.RRDReceipt{
		Origin: goRRDOrigin(info.origin), Dataset: profile.RRDDataset(info.dataset),
		Consistency: profile.RRDConsistency(info.consistency), Length: int(info.length),
	}}
	if info.sha256.length != C.size_t(hex.EncodedLen(len(result.Receipt.SHA256))) {
		return profile.RRDArchive{}, badArchive
	}
	if _, err := hex.Decode(result.Receipt.SHA256[:], bytesOf(info.sha256)); err != nil {
		return profile.RRDArchive{}, badArchive
	}
	result.Bytes = append([]byte(nil), unsafe.Slice((*byte)(unsafe.Pointer(raw.data)), int(raw.length))...)
	return result, nil
}

func cRRDText(args *memory, text string) C.bigip_bytes {
	return C.bigip_bytes{
		data: (*C.uint8_t)(unsafe.Pointer(args.text(text, "RRD origin or digest"))), length: C.size_t(len(text)),
	}
}

func cRRDOrigin(args *memory, origin profile.RRDOrigin) C.bigip_rrd_origin {
	return C.bigip_rrd_origin{
		authority: cRRDText(args, origin.Authority), boot_id: cRRDText(args, origin.BootID),
		device: C.bigip_read_device{
			member: cRRDText(args, origin.Device.Member), version: cRRDText(args, origin.Device.Version),
			build: cRRDText(args, origin.Device.Build),
		},
	}
}

func goRRDOrigin(origin C.bigip_rrd_origin) profile.RRDOrigin {
	return profile.RRDOrigin{
		Authority: string(bytesOf(origin.authority)), BootID: string(bytesOf(origin.boot_id)),
		Device: profile.DeviceIdentity{
			Member: string(bytesOf(origin.device.member)), Version: string(bytesOf(origin.device.version)),
			Build: string(bytesOf(origin.device.build)),
		},
	}
}

//export bigipGoRRDOrigin
func bigipGoRRDOrigin(held C.uintptr_t, answer *C.bigip_rrd_origin_answer) C.bool {
	r := cgo.Handle(held).Value().(*rrdRegistration)
	if r.interrupted() || !bool(C.bigip_rrd_origin_active(answer)) {
		return false
	}
	pending := startCallback(func() (profile.RRDOrigin, error) {
		if err := r.ctx.Err(); err != nil {
			return profile.RRDOrigin{}, err
		}
		return r.provider.Origin(r.ctx)
	})
	select {
	case <-r.ctx.Done():
		r.interrupted()
		return false
	case result := <-pending:
		if r.interrupted() || !result.ok || result.err != nil {
			r.err = result.err
			return false
		}
		var args memory
		defer args.release()
		found := cRRDOrigin(&args, result.result)
		if args.err != nil {
			r.err = args.err
			return false
		}
		return C.bigip_rrd_origin_set(answer, &found)
	}
}

type rrdChunk struct {
	bytes []byte
	done  chan bool
}

type rrdWriter struct {
	chunks chan rrdChunk
	closed chan struct{}
}

func (w *rrdWriter) Write(data []byte) (int, error) {
	// Keep the input borrowed until the native callback has copied it. An
	// unbuffered send either gains an owner or fails when the relay has closed.
	chunk := rrdChunk{bytes: data, done: make(chan bool, 1)}
	select {
	case <-w.closed:
		return 0, io.ErrClosedPipe
	case w.chunks <- chunk:
		if !<-chunk.done {
			return 0, io.ErrShortWrite
		}
		return len(data), nil
	}
}

//export bigipGoRRDCopy
func bigipGoRRDCopy(held C.uintptr_t, expected *C.bigip_rrd_origin, dataset C.bigip_rrd_dataset,
	limit C.size_t, transfer *C.bigip_rrd_transfer,
) C.bool {
	r := cgo.Handle(held).Value().(*rrdRegistration)
	if r.interrupted() || !bool(C.bigip_rrd_transfer_active(transfer)) {
		return false
	}
	origin := goRRDOrigin(*expected)
	request := profile.RRDArchiveRequest{Dataset: profile.RRDDataset(dataset), MaxBytes: int(limit)}
	writer := &rrdWriter{chunks: make(chan rrdChunk), closed: make(chan struct{})}
	defer close(writer.closed)
	pending := startCallback(func() (profile.RRDReceipt, error) {
		if err := r.ctx.Err(); err != nil {
			return profile.RRDReceipt{}, err
		}
		return r.provider.Copy(r.ctx, origin, request, writer)
	})
	for {
		select {
		case <-r.ctx.Done():
			r.interrupted()
			return false
		case chunk := <-writer.chunks:
			if r.interrupted() {
				chunk.done <- false
				return false
			}
			accepted := bool(C.bigip_rrd_transfer_write(transfer, C.bigip_bytes{
				data: (*C.uint8_t)(unsafe.Pointer(unsafe.SliceData(chunk.bytes))), length: C.size_t(len(chunk.bytes)),
			}))
			chunk.done <- accepted
			if !accepted {
				return false
			}
		case result := <-pending:
			if r.interrupted() || !result.ok || result.err != nil {
				r.err = result.err
				return false
			}
			return r.finish(transfer, result.result)
		}
	}
}

func (r *rrdRegistration) finish(transfer *C.bigip_rrd_transfer, result profile.RRDReceipt) C.bool {
	var args memory
	defer args.release()
	if result.Length < 0 {
		r.err = argumentError("the RRD receipt length is negative")
		return false
	}
	found := C.bigip_rrd_receipt{
		origin: cRRDOrigin(&args, result.Origin), dataset: C.bigip_rrd_dataset(result.Dataset),
		consistency: C.bigip_rrd_consistency(result.Consistency), length: C.size_t(result.Length),
		sha256: cRRDText(&args, hex.EncodeToString(result.SHA256[:])),
	}
	if args.err != nil {
		r.err = args.err
		return false
	}
	return C.bigip_rrd_transfer_finish(transfer, &found)
}
