// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"unsafe"
)

func preview(made *C.bigip_preview) *Preview {
	defer C.bigip_preview_free(made)
	copied := &Preview{
		digest: goText(C.bigip_preview_digest(made)),
		ready:  bool(C.bigip_preview_ready(made)),
		json:   []byte(goText(C.bigip_preview_json(made))),
	}
	for index := range C.bigip_preview_change_count(made) {
		change := C.bigip_preview_change_at(made, index)
		var path []string
		if change.path_count != 0 {
			for _, name := range unsafe.Slice(change.path, int(change.path_count)) {
				path = append(path, goText(name))
			}
		}
		copied.changes = append(copied.changes, Change{
			Key:            goKey(change.key),
			Path:           path,
			Classification: goText(change.classification),
			Before:         value(&change.before),
			Operation:      goText(change.operation),
			Value:          value(&change.value),
		})
	}
	for index := range C.bigip_preview_blocker_count(made) {
		copied.blockers = append(copied.blockers, lent(C.bigip_preview_blocker_at(made, index)))
	}
	for index := range C.bigip_preview_irreversible_count(made) {
		copied.irreversible = append(copied.irreversible, lent(C.bigip_preview_irreversible_at(made, index)))
	}
	for index := range C.bigip_preview_in_place_count(made) {
		copied.inPlace = append(copied.inPlace, lent(C.bigip_preview_in_place_at(made, index)))
	}
	for index := range C.bigip_preview_warning_count(made) {
		copied.warnings = append(copied.warnings, lent(C.bigip_preview_warning_at(made, index)))
	}
	for index := range C.bigip_preview_group_count(made) {
		group := Group{Driver: goText(C.bigip_preview_group_driver(made, index))}
		for at := range C.bigip_preview_group_key_count(made, index) {
			key := C.bigip_preview_group_key_at(made, index, at)
			group.Keys = append(group.Keys, goKey(key))
		}
		copied.groups = append(copied.groups, group)
	}
	return copied
}
