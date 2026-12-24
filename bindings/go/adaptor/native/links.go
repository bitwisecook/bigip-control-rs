// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import "unsafe"

// libraryView is the view of the library that a [View] keeps.
type libraryView struct{ h *handle }

func (view *libraryView) release() { view.h.close() }

func keyOf(object unsafe.Pointer) *C.bigip_key {
	return C.bigip_observation_key((*C.bigip_observation)(object))
}

// takeLinks copies links, and frees them.
func takeLinks(links *C.bigip_links) (lentLinks, bool) {
	defer C.bigip_links_free(links)
	count := int(C.bigip_links_count(links))
	found, keys := make([]Link, count), make([]Key, count)
	for index := range found {
		at := C.size_t(index)
		found[index] = Link{
			Name:   goText(C.bigip_links_name_at(links, at)),
			Field:  goText(C.bigip_links_field_at(links, at)),
			Reason: Reason(goText(C.bigip_links_reason_at(links, at))),
			Err:    lent(C.bigip_links_error_at(links, at)),
		}
		if key := C.bigip_links_key_at(links, at); key != nil {
			keys[index] = goKey(key)
		}
	}
	return lentLinks{found, keys}, bool(C.bigip_links_complete(links))
}

func (view *libraryView) links(object unsafe.Pointer, field, through, kind string) (lentLinks, error) {
	ptr, ok := view.h.use()
	if !ok {
		return lentLinks{}, closedError("view")
	}
	defer view.h.done()
	var args memory
	defer args.release()
	name, part, wanted := args.text(field, "field"), args.optional(through, "field"), args.optional(kind, "kind")
	if args.err != nil {
		return lentLinks{}, args.err
	}
	var links *C.bigip_links
	var problem *C.bigip_error
	if C.bigip_view_links((*C.bigip_view)(ptr), keyOf(object), name, part, wanted, &links, &problem) != C.BIGIP_SUCCEEDED {
		return lentLinks{}, failure(problem)
	}
	found, _ := takeLinks(links)
	return found, nil
}

func (view *libraryView) users(object unsafe.Pointer) (lentLinks, bool, error) {
	ptr, ok := view.h.use()
	if !ok {
		return lentLinks{}, false, closedError("view")
	}
	defer view.h.done()
	var links *C.bigip_links
	var problem *C.bigip_error
	if C.bigip_view_users((*C.bigip_view)(ptr), keyOf(object), &links, &problem) != C.BIGIP_SUCCEEDED {
		return lentLinks{}, false, failure(problem)
	}
	found, complete := takeLinks(links)
	return found, complete, nil
}

func (view *libraryView) fieldError(object unsafe.Pointer, field string) error {
	ptr, ok := view.h.use()
	if !ok {
		return closedError("view")
	}
	defer view.h.done()
	var args memory
	defer args.release()
	name := args.text(field, "field")
	if args.err != nil {
		return args.err
	}
	var problem *C.bigip_error
	if C.bigip_view_check_field((*C.bigip_view)(ptr), keyOf(object), name, &problem) != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

func (view *libraryView) partsError(object unsafe.Pointer, field, kind string) error {
	ptr, ok := view.h.use()
	if !ok {
		return closedError("view")
	}
	defer view.h.done()
	var args memory
	defer args.release()
	name, part := args.text(field, "field"), args.text(kind, "kind")
	if args.err != nil {
		return args.err
	}
	var problem *C.bigip_error
	if C.bigip_view_check_parts((*C.bigip_view)(ptr), keyOf(object), name, part, &problem) != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

func (view *libraryView) kindError(kind string) error {
	ptr, ok := view.h.use()
	if !ok {
		return closedError("view")
	}
	defer view.h.done()
	var args memory
	defer args.release()
	name := args.text(kind, "kind")
	if args.err != nil {
		return args.err
	}
	var problem *C.bigip_error
	if C.bigip_view_check_kind((*C.bigip_view)(ptr), name, &problem) != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

func (view *libraryView) objectError(key Key) error {
	ptr, ok := view.h.use()
	if !ok {
		return closedError("view")
	}
	defer view.h.done()
	var args memory
	defer args.release()
	kind, name := args.text(key.Kind, "kind"), args.optional(key.Name, "name")
	if args.err != nil {
		return args.err
	}
	var problem *C.bigip_error
	if C.bigip_view_check_object((*C.bigip_view)(ptr), kind, name, &problem) != C.BIGIP_SUCCEEDED {
		return failure(problem)
	}
	return nil
}

func (view *libraryView) pair(certificate unsafe.Pointer, other retainedView, key unsafe.Pointer) (bool, error) {
	keys, ok := other.(*libraryView)
	if !ok {
		return false, closedError("view")
	}
	ptr, ok := view.h.use()
	if !ok {
		return false, closedError("view")
	}
	defer view.h.done()
	from, ok := keys.h.use()
	if !ok {
		return false, closedError("view")
	}
	defer keys.h.done()
	var pair C.bool
	var problem *C.bigip_error
	if C.bigip_view_is_pair((*C.bigip_view)(ptr), keyOf(certificate), (*C.bigip_view)(from), keyOf(key), &pair, &problem) != C.BIGIP_SUCCEEDED {
		return false, failure(problem)
	}
	return bool(pair), nil
}

func (connection *Connection) make(authority string) (*C.bigip_driver, error) {
	return makeDriver(connection, "driver of "+authority, func(c *C.bigip_connection, out **C.bigip_driver, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_of(c, out, problem)
	})
}
