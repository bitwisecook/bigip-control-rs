// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package objects has a Go type for each kind of object of a BIG-IP, such as
// [LTMVirtual] and [SysFileSSLCert]. A program gets an object from a view, and
// follows its links with methods:
//
//	server, err := objects.Get[objects.LTMVirtual](view, "/Shop/checkout")
//	pool, err := server.DefaultPool()
//	members, err := pool.Members()
//	for name, member := range members.All() {
//		node, err := member.Node()
//	}
//
// A method for a field returns its value and an error. The error is
// [ErrNotSet] for a field that is not set on the device. It is another error
// if the driver cannot give the field, or if the load did not read it. A call
// here does no I/O: only [native.Device.Load] reads.
//
// The value of a field has the Go type of its meaning: [time.Time],
// [model.Address], a bool for enabled and disabled, or a type of the words that
// BIG-IP accepts.
//
// Two objects are equal with == if they are the same object of the same view.
//
// The functions with a name such as [EditLTMPool] change an object in a
// transaction.
package objects
