// SPDX-License-Identifier: MIT

//go:build !cgo

package bigip

import "fmt"

func invokeNative([]byte) ([]byte, error) {
	return nil, fmt.Errorf("native BIG-IP operations require cgo: %w", ErrUnsupported)
}
