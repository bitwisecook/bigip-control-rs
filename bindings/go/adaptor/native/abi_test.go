// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

import (
	"errors"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

func TestTheLibraryRefusesHeadersOfAnotherVersion(t *testing.T) {
	if err := checkABI(); err != nil {
		t.Fatal(err)
	}
	var refused *bigip.Error
	if err := abiError(headerABIVersion ^ 1); !errors.As(err, &refused) || refused.Code != "bigip.abi.version" || refused.Class != bigip.ClassUnsupported {
		t.Fatalf("another version gave %v", err)
	}
}
