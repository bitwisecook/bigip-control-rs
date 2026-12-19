// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

// Settlements returns the number of calls of an exchange, a resolver or a
// credentials function that settled.
func Settlements() uint64 { return settlements.Load() }
