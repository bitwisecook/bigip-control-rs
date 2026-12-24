// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import "unsafe"

// The numbers of the types are those of the library.
var (
	_ [VariableOutside]struct{} = [C.BIGIP_VARIABLE_OUTSIDE]struct{}{}
	_ [RangePorts]struct{}      = [C.BIGIP_RANGE_PORTS]struct{}{}
)

func variableValue(value *C.bigip_variable_value) VariableValue {
	return VariableValue{
		Type:        VariableType(value._type),
		Flag:        bool(value.flag),
		Number:      int64(value.number),
		LargeNumber: uint64(value.large_number),
		Text:        C.GoString(value.text),
	}
}

func (view *libraryView) variable(key unsafe.Pointer, part variablePart) (VariableValue, VariableRange, error) {
	ptr, ok := view.h.use()
	if !ok {
		return VariableValue{}, VariableRange{}, closedError("view")
	}
	defer view.h.done()
	var found *C.bigip_variable
	var problem *C.bigip_error
	var result C.bigip_result
	switch part {
	case partValue:
		result = C.bigip_view_variable((*C.bigip_view)(ptr), keyOf(key), &found, &problem)
	case partDefault:
		result = C.bigip_view_variable_default((*C.bigip_view)(ptr), keyOf(key), &found, &problem)
	default:
		result = C.bigip_view_variable_range((*C.bigip_view)(ptr), keyOf(key), &found, &problem)
	}
	if result != C.BIGIP_SUCCEEDED {
		return VariableValue{}, VariableRange{}, failure(problem)
	}
	defer C.bigip_variable_free(found)
	permits := C.bigip_variable_permits(found)
	words := make([]string, 0, int(permits.word_count))
	for _, word := range unsafe.Slice(permits.words, int(permits.word_count)) {
		words = append(words, C.GoString(word))
	}
	return variableValue(C.bigip_variable_get(found)), VariableRange{
		Type:  RangeType(permits._type),
		Words: words,
		Min:   variableValue(&permits.min),
		Max:   variableValue(&permits.max),
		Text:  C.GoString(permits.text),
	}, nil
}
