// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

// field copies a field that the library lends.
func field(source *C.bigip_field) Field {
	if source == nil {
		return Field{State: Unread}
	}
	return Field{Name: goText(source.name), State: FieldState(source.state), Value: value(&source.value)}
}

func observation(source *C.bigip_observation) *Observation {
	key := C.bigip_observation_key(source)
	made := &Observation{
		key:    Key{Kind: goText(C.bigip_key_kind(key)), Name: goText(C.bigip_key_name(key))},
		source: goText(C.bigip_observation_source(source)),
	}
	switch C.bigip_observation_presence(source) {
	case 1:
		made.presence = Present
	case 0:
		made.presence = Absent
	}
	var revision C.uint64_t
	if C.bigip_observation_revision(source, &revision) {
		made.revision, made.hasRevision = uint64(revision), true
	}
	for index := range C.bigip_observation_field_count(source) {
		item := C.bigip_observation_field_at(source, index)
		copied := field(item)
		made.fields = append(made.fields, copied)
		// A field that another driver gave has the name of that driver.
		if driver := goText(C.bigip_observation_field_source(source, item.name)); driver != "" && driver != made.source {
			if made.sources == nil {
				made.sources = map[string]string{}
			}
			made.sources[copied.Name] = driver
		}
	}
	for index := range C.bigip_observation_part_count(source) {
		made.parts = append(made.parts, Part{
			Name:        goText(C.bigip_observation_part_name(source, index)),
			Observation: observation(C.bigip_observation_part_at(source, index)),
		})
	}
	return made
}

// libraryView is the view of the library that a [View] keeps.
type libraryView struct{ h *handle }

func (view *libraryView) release() { view.h.close() }
