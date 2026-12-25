// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package document reads the documents of the engines that extend BIG-IP: AS3
// and Declarative Onboarding (DO) declarations, FAST and iApps requests, and
// the documents of the Declarative API. It does no I/O.
//
// Each engine has a package with a type for each of its classes, such as
// [github.com/bitwisecook/bigip-control-rs/bindings/go/document/as3]. Its Parse
// function returns a [Document]:
//
//	declaration, err := as3.Parse(text)
//	if err != nil {
//		return err
//	}
//	for _, service := range document.All[as3.ServiceHTTPS](declaration) {
//		pool, err := service.Pool().Object()
//		if errors.Is(err, objects.ErrNotSet) {
//			continue
//		}
//		...
//	}
//
// Each property is a method that returns the value in its own type, and an
// error. A property that the document does not give has its default, or the
// error [objects.ErrNotSet]. A value of a wrong type, and a necessary property
// that is not there, have an error with the class [bigip.ClassInvalid]. A link
// that leads to nothing has the class [bigip.ClassNotFound].
//
// A type with variants, such as as3.Monitor, is in the type of each variant, so
// an as3.MonitorHTTP has the methods of both. A type switch on an [Object] finds
// the variant.
package document
