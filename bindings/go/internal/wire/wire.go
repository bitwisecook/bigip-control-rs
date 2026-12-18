// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package wire connects the layer packages of the binding to the request and
// the reply of the binding protocol, without public names.
//
// A lower package cannot import a higher one. Thus each package sets its part
// here when the program starts, and a lower package calls it. A program that
// has a value of a type, or that can name an error type, also has the package
// of that type, so each part is always present when it is necessary.
package wire

import (
	"encoding/json"
	"reflect"
)

var (
	// Encode writes a request of the binding protocol. Package bigip sets it.
	Encode func(operation string, input any) ([]byte, error)
	// Decode reads a reply of the binding protocol into the pointer result.
	// Package bigip sets it.
	Decode func(reply []byte, result any) error

	// Credentials returns the password and the passphrase of a driver. found is
	// false if the value is not a driver. Package transport sets it.
	Credentials func(value reflect.Value) (password string, passphrase *string, found bool)

	// SecretFailure returns the error for the detail of a failed write of a
	// secret, or nil for a failure of another type. Package secret sets it.
	SecretFailure func(failure error, detail json.RawMessage) error
	// TmshFailure returns the error for the detail of a failed change through
	// tmsh, or nil for a failure of another type. Package tmsh sets it.
	TmshFailure func(failure error, detail json.RawMessage) error
	// DeclaredFailure returns the error for the detail of a failure of the
	// Declarative API. Package declared sets it.
	DeclaredFailure func(failure error, detail json.RawMessage) error

	// Failure makes the error of the taxonomy from an error record of the
	// library. Package bigip sets it.
	Failure func(record []byte) error
)

// Sealed is the argument of a method that only the packages of this module can
// implement, because no other module can name this type.
type Sealed struct{}
