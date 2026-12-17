// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package native runs the library in this process, for a driver that you write.
// It has no functions of its own. Import it for its effect:
//
//	import _ "github.com/bitwisecook/bigip-control-rs/bindings/go/transport/native"
//
// Then RESTOver in the package transport makes a driver from your transport.
//
// The package needs cgo, a C compiler and libbigip-control.a. The package in a
// release has the library for one platform. For another platform, build the
// library and put its folder in CGO_LDFLAGS, for example "-L/opt/bigip/lib". If
// cgo is off, the package compiles, and each call that needs it returns an
// error.
//
// On Linux, do not use Go 1.26.11 or 1.27.4. They stop with "disallowed LTO
// section". Go 1.26.12 and 1.27.5 do not have this problem.
package native
