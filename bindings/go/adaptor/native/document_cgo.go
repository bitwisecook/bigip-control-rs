// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"encoding/json"
	"unsafe"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
)

func init() { documents.read, documents.view = readDocument, documentView }

// private copies a text that can have secrets, and clears it after the call.
func (m *memory) private(text []byte) *C.char {
	block := m.alloc(uintptr(len(text) + 1))
	held := unsafe.Slice((*byte)(block), len(text))
	copy(held, text)
	m.cleanup = append(m.cleanup, func() { clear(held) })
	return (*C.char)(block)
}

func readDocument(engine, class string, document []byte) (json.RawMessage, error) {
	if err := checkABI(); err != nil {
		return nil, err
	}
	input := struct {
		Engine   string          `json:"engine"`
		Class    string          `json:"class,omitempty"`
		Objects  bool            `json:"objects"`
		Document json.RawMessage `json:"document"`
	}{engine, class, true, document}
	request, err := wire.Encode("document_read", input)
	if err != nil {
		return nil, err
	}
	defer clear(request)
	var args memory
	defer args.release()
	var reply *C.char
	var problem *C.bigip_error
	// Without a driver, the library runs the operation in this process.
	if C.bigip_driver_invoke(nil, nil, args.private(request), nil, &reply, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	defer C.bigip_text_free(reply)
	var result json.RawMessage
	err = wire.Decode([]byte(goText(reply)), &result)
	return result, err
}

func documentView(engine string, document []byte) (*View, error) {
	if err := checkABI(); err != nil {
		return nil, err
	}
	var args memory
	defer args.release()
	name, text := args.text(engine, "engine"), args.private(document)
	if args.err != nil {
		return nil, args.err
	}
	var view *C.bigip_view
	var problem *C.bigip_error
	if C.bigip_document_view(name, nil, text, nil, &view, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return newView(view), nil
}

func (view *libraryView) documentObject(pointer string, index int) (Key, error) {
	ptr, ok := view.h.use()
	if !ok {
		return Key{}, closedError("view")
	}
	defer view.h.done()
	var args memory
	defer args.release()
	block := args.text(pointer, "pointer")
	if args.err != nil {
		return Key{}, args.err
	}
	var key *C.bigip_key
	var problem *C.bigip_error
	if C.bigip_view_document_object((*C.bigip_view)(ptr), block, C.size_t(index), &key, &problem) != C.BIGIP_SUCCEEDED {
		return Key{}, failure(problem)
	}
	if key == nil {
		return Key{}, nil
	}
	return goKey(key), nil
}

func (view *libraryView) named(kinds []string, name string) (Key, error) {
	ptr, ok := view.h.use()
	if !ok {
		return Key{}, closedError("view")
	}
	defer view.h.done()
	var args memory
	defer args.release()
	list, path := args.texts(kinds, "kind"), args.text(name, "name")
	if args.err != nil {
		return Key{}, args.err
	}
	var key *C.bigip_key
	var problem *C.bigip_error
	if C.bigip_view_named((*C.bigip_view)(ptr), list, C.size_t(len(kinds)), path, &key, &problem) != C.BIGIP_SUCCEEDED {
		return Key{}, failure(problem)
	}
	return goKey(key), nil
}
