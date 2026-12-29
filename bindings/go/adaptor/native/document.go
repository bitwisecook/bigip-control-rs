// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package native

import (
	"encoding/json"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

// documents are the calls of the library for a document. Without cgo, they are
// nil.
var documents struct {
	read func(engine, class string, document []byte) (json.RawMessage, error)
	view func(engine string, document []byte) (*View, error)
}

func needsLibrary() error {
	return &bigip.Error{Code: "bigip.go.cgo", Class: bigip.ClassInvalid, Message: "a program without cgo cannot read a document"}
}

// ReadDocument returns the blocks, the links and the check of a document of an
// engine such as as3, in the form of the binding protocol. A class reads one
// object. The package document has the types. It does no I/O.
func ReadDocument(engine, class string, document []byte) (json.RawMessage, error) {
	if documents.read == nil {
		return nil, needsLibrary()
	}
	return documents.read(engine, class, document)
}

// DocumentView returns the native objects that a document sets, as a view of a
// device has them. The engine is do or declarative-api. It does no I/O. A field
// that the document does not give is unread, and a secret has no text.
func DocumentView(engine string, document []byte) (*View, error) {
	if documents.view == nil {
		return nil, needsLibrary()
	}
	return documents.view(engine, document)
}

// DocumentObject returns an object that a block sets, in a view of
// [DocumentView]. The pointer is the JSON pointer of the block. The main object
// has the index 0. After the last one, it returns nil without an error.
func (view *View) DocumentObject(pointer string, index int) (*Observation, error) {
	library, err := view.library()
	if err != nil {
		return nil, err
	}
	key, err := library.documentObject(pointer, index)
	if err != nil || key == (Key{}) {
		return nil, err
	}
	return view.find(key), nil
}

// Named returns the object with a full path and one of some kinds. A kind such
// as ltm/monitor/* is each monitor, and no kind is every kind. The error tells
// if the load did not read a kind, or if the device does not have the object.
func (view *View) Named(kinds []string, name string) (*Observation, error) {
	library, err := view.library()
	if err != nil {
		return nil, err
	}
	key, err := library.named(kinds, name)
	if err != nil {
		return nil, err
	}
	return view.find(key), nil
}
