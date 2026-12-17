// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package seal keeps a value out of the output of fmt.
package seal

// Sealed holds a value that fmt must not show, such as settings with a
// password. fmt shows a function only as its address. A pointer to it is
// comparable, so the values that hold it stay comparable.
//
// fmt cannot call the String method of a field that is not exported, and then
// shows the fields of the value. A sealed value has no fields that fmt can
// show.
type Sealed[T any] struct{ value func() T }

// New seals a value.
func New[T any](value T) *Sealed[T] { return &Sealed[T]{func() T { return value }} }

// Get returns the value, or the zero value if there is none.
func (s *Sealed[T]) Get() (value T) {
	if s != nil {
		value = s.value()
	}
	return value
}
