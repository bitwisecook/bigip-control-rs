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
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io"
	"runtime/cgo"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

// EncryptedUCSRequest identifies the reviewed archive and its physical REST member.
type EncryptedUCSRequest struct {
	Device profile.DeviceIdentity
	Name   string
	Size   uint64
	SHA256 [sha256.Size]byte
}

// EncryptedUCSReceipt identifies the verified member and completely streamed bytes.
type EncryptedUCSReceipt struct {
	Device profile.DeviceIdentity
	Size   uint64
	SHA256 [sha256.Size]byte
}

// DownloadEncryptedUCS streams an acknowledged encrypted UCS into private
// staging. Publish the output only on success. A failure can leave partial
// or unverified bytes in the writer. If the writer has a Flush method, it is
// flushed after verification. Cancellation does not interrupt an active Write.
func (device *Device) DownloadEncryptedUCS(ctx context.Context, request EncryptedUCSRequest,
	maxBytes uint64, staging io.Writer,
) (EncryptedUCSReceipt, error) {
	if staging == nil || maxBytes == 0 {
		return EncryptedUCSReceipt{}, argumentError("UCS download requires a staged writer and a positive byte limit")
	}
	ptr, ok := device.h.use()
	if !ok {
		return EncryptedUCSReceipt{}, closedError("device")
	}
	args := &memory{}
	input := (*C.bigip_encrypted_ucs_request)(args.alloc(C.sizeof_bigip_encrypted_ucs_request))
	span := func(text string) C.bigip_bytes {
		return C.bigip_bytes{data: (*C.uint8_t)(unsafe.Pointer(args.text(text, "physical device identity"))),
			length: C.size_t(len(text))}
	}
	*input = C.bigip_encrypted_ucs_request{
		device: C.bigip_read_device{
			member: span(request.Device.Member), version: span(request.Device.Version), build: span(request.Device.Build),
		},
		name: args.text(request.Name, "UCS basename"), size: C.uint64_t(request.Size),
		sha256: args.text(hex.EncodeToString(request.SHA256[:]), "UCS digest"),
	}
	state := &ucsOutput{ctx: ctx, writer: staging}
	held := cgo.NewHandle(state)
	defer held.Delete()
	raw, err := wait(ctx, []*handle{device.h}, args, func(call *C.bigip_call, out *unsafe.Pointer,
		problem **C.bigip_error,
	) C.bigip_result {
		return C.bigip_go_download_encrypted_ucs((*C.bigip_device)(ptr), input, C.uint64_t(maxBytes),
			C.uintptr_t(held), call, (**C.bigip_ucs_receipt)(unsafe.Pointer(out)), problem)
	})
	if err != nil {
		if state.err != nil {
			err = errors.Join(err, state.err)
		}
		return EncryptedUCSReceipt{}, err
	}
	receipt := (*C.bigip_ucs_receipt)(raw)
	defer C.bigip_ucs_receipt_free(receipt)
	var info C.bigip_ucs_receipt_info
	result := EncryptedUCSReceipt{}
	if !C.bigip_ucs_receipt_get_info(receipt, &info) ||
		info.sha256.length != C.size_t(hex.EncodedLen(len(result.SHA256))) {
		return EncryptedUCSReceipt{}, &bigip.Error{
			Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "invalid native UCS receipt",
		}
	}
	if _, err := hex.Decode(result.SHA256[:], bytesOf(info.sha256)); err != nil {
		return EncryptedUCSReceipt{}, &bigip.Error{
			Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "invalid native UCS digest",
		}
	}
	result.Device = profile.DeviceIdentity{
		Member: string(bytesOf(info.device.member)), Version: string(bytesOf(info.device.version)),
		Build: string(bytesOf(info.device.build)),
	}
	result.Size = uint64(info.size)
	return result, nil
}

type ucsOutput struct {
	ctx    context.Context
	writer io.Writer
	err    error
}

func (output *ucsOutput) run(stage func() error) (ok C.bool) {
	defer func() {
		if recover() != nil {
			output.err = errors.New("the UCS staging writer panicked")
			ok = false
		}
	}()
	output.err = output.ctx.Err()
	if output.err == nil {
		output.err = stage()
	}
	return C.bool(output.err == nil)
}

//export bigipGoUCSWrite
func bigipGoUCSWrite(held C.uintptr_t, part C.bigip_bytes) C.bool {
	output := cgo.Handle(held).Value().(*ucsOutput)
	return output.run(func() error {
		// Copy this bounded part before calling Go code. No native buffer is retained by the writer.
		data := bytesOf(part)
		written, err := output.writer.Write(data)
		if err == nil && written != len(data) {
			return io.ErrShortWrite
		}
		return err
	})
}

//export bigipGoUCSFlush
func bigipGoUCSFlush(held C.uintptr_t) C.bool {
	output := cgo.Handle(held).Value().(*ucsOutput)
	return output.run(func() error {
		if writer, ok := output.writer.(interface{ Flush() error }); ok {
			return writer.Flush()
		}
		return nil
	})
}
