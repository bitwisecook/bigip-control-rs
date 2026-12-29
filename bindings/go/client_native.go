// SPDX-License-Identifier: MIT

//go:build cgo

package bigip

/*
#cgo CFLAGS: -I${SRCDIR}/adaptor/native -I${SRCDIR}/../c
#cgo LDFLAGS: -L${SRCDIR}/adaptor/native -lbigip-control
#cgo linux LDFLAGS: -lpthread -ldl -lm
#include "bigip.h"
*/
import "C"

import (
	"fmt"
	"sync"
	"unsafe"
)

var checkProtocolABI = sync.OnceValue(func() error {
	var failure *C.bigip_error
	if C.bigip_abi_check(C.BIGIP_ABI_VERSION, &failure) == C.BIGIP_SUCCEEDED {
		return nil
	}
	return nativeProtocolFailure(failure)
})

func nativeProtocolFailure(failure *C.bigip_error) error {
	if failure == nil {
		return fmt.Errorf("native BIG-IP binding failed without an error record")
	}
	defer C.bigip_error_free(failure)
	return decodeError([]byte(C.GoString(C.bigip_error_record(failure))))
}

func invokeNative(request []byte) ([]byte, error) {
	if err := checkProtocolABI(); err != nil {
		return nil, err
	}
	// The native call consumes the string synchronously. The bytes contain
	// no pointers and the library makes and clears its own copy.
	input := make([]byte, len(request)+1)
	copy(input, request)
	defer clear(input)
	var reply *C.char
	var failure *C.bigip_error
	if C.bigip_driver_invoke(nil, nil, (*C.char)(unsafe.Pointer(&input[0])), nil, &reply, &failure) != C.BIGIP_SUCCEEDED {
		return nil, nativeProtocolFailure(failure)
	}
	defer C.bigip_text_free(reply)
	return []byte(C.GoString(reply)), nil
}
