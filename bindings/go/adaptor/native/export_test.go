// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

// Settlements returns the number of calls of a driver or a resolver that
// settled.
func Settlements() uint64 { return settlements.Load() }
