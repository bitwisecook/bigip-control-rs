// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package bigip reads BIG-IP configuration and plans changes to it.
//
// Put bigip-control-bridge on PATH, or set [Client.Executable]. Each call takes
// a context. If the context ends, the bridge process stops.
//
// This package has the [Client], the [APIError], [Client.Invoke], and the
// error taxonomy: [Error], [InDoubtError], [RefusedError], [PartialError], a
// sentinel for each class, such as [ErrNotFound], and [Retryable]. Each layer
// has a package of its own, below this folder:
//
//   - transport: the settings of a driver, such as REST, TMSHOverSSH and
//     Archive, and RESTOver for your own [net/http.RoundTripper]. To use your
//     transport, import the package transport/native, which needs cgo.
//     Exchange is your own sender of iControl REST requests, for a connection
//     of adaptor/native.
//   - secret: SecretToken in place of a secret, the SecretResolver of a
//     driver, the resolvers of the package, and the SecretAgent.
//   - driver/rest, driver/tmsh and driver/declared: raw REST routes, tmsh, and
//     the Declarative API. driver/declared plans a change to an application.
//   - model: paths, addresses, endpoints, object identities, the views of a
//     load, the typed LTM objects and the drafts of a change.
//   - adaptor/native: the front door, in this process. Make a Connection and a
//     driver over it, Open an adaptor with the Drivers, get the Device of an
//     authority, Load objects into a View, and change them
//     through a Transaction, which gives a durable Run and its Outcome. It needs
//     cgo, because the bridge cannot hold a session, a transaction or a run.
//   - adaptor: the Adaptor of a device or an archive. Connect it to follow
//     virtual servers, pools, monitors and DNS objects. Use Adaptor.Load to read
//     linked objects into a model.View. Adaptor.WriteSecret sends the value of a
//     secret to a device, and Adaptor.TmshWriter changes a device through tmsh.
//   - estate: the manifest of an estate. Preview changes to many authorities,
//     or rehearse a deployment on a fixture.
//   - application: the stages of a release.
//   - profile: timing and connection samples, and the decoders of profiler
//     captures.
//
// Use [Client.Invoke] for an operation of the binding protocol that has no
// typed function.
package bigip
