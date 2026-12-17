// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build !cgo

package native

import (
	"context"
	"errors"
	"net/http"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/library"
)

func init() {
	library.Invoke = func(context.Context, []byte, string, http.RoundTripper, bool) ([]byte, error, error) {
		return nil, nil, errors.New("this program was built without cgo, " +
			"which a driver with a Transport requires. Install a C compiler and set CGO_ENABLED=1")
	}
}
