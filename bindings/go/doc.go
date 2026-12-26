// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package bigip reads BIG-IP configuration and plans changes to it.
//
// The package adaptor/native connects to a device or an archive. It runs the
// library in this process, and needs cgo. The other packages have the types and
// the calculations that need no connection. They run bigip-control-bridge: put
// it on PATH, or set [Client.Executable]. Each call takes a context. If the
// context ends, the bridge process stops.
//
// This package has the [Client], the [APIError], [Client.Invoke], and the
// error taxonomy: [Error], [InDoubtError], [RefusedError], [PartialError], a
// sentinel for each class, such as [ErrNotFound], and [Retryable]. For checked
// changes, see [Errors and recovery]. Each layer
// has a package of its own, below this folder:
//
//   - transport: Exchange, your own sender of iControl REST requests, for a
//     connection of adaptor/native.
//   - secret: SecretToken in place of a secret, the SecretResolver of a
//     driver, the resolvers of the package, and the SecretAgent.
//   - driver/rest, driver/tmsh and driver/declared: the requests and the
//     replies of raw REST routes, tmsh and the Declarative API. A driver of
//     adaptor/native sends them. driver/declared also plans a change to an
//     application.
//   - model: paths, addresses, endpoints, object identities, the views of a
//     load, the typed LTM objects and the drafts of a change.
//   - adaptor/native: the front door, in this process. Make a Connection and a
//     driver over it, Open an adaptor with the Drivers, get the Device of an
//     authority, Load objects into a View, and change them through a
//     Transaction, which gives a durable Run and its Outcome. View.Model gives
//     the typed objects of model, with their links. A driver also has the raw
//     calls: RestDriver.Inspect, TmshDriver.Read and TmshDriver.Writer.
//   - estate: the manifest of an estate. Preview changes to many authorities
//     from saved observations, or rehearse a deployment on a fixture. To read
//     the authorities, use Drivers.PreviewEstate of adaptor/native.
//   - application: the stages of a release.
//   - profile: timing and connection samples, and the decoders of profiler
//     captures.
//
// Use [Client.Invoke] for an operation of the binding protocol that has no
// typed function.
//
// [Errors and recovery]: https://bitwisecook.github.io/bigip-control-rs/bindings/go/docs/errors-and-recovery.html
package bigip
