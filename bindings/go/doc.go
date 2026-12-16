// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package bigip reads BIG-IP configuration and plans changes to it.
//
// Put bigip-control-bridge on PATH, or set [Client.Executable]. Each call takes
// a context. If the context ends, the bridge process stops.
//
// Connect an [Adaptor] to an archive or a device to follow virtual servers,
// pools, monitors and DNS objects. Use [Adaptor.Load] to read linked objects
// into a [View], and [Draft] to plan changes to them. Use [Estate] to preview
// changes to many authorities, or to rehearse a deployment on a fixture.
//
// Put a [SecretToken] in a plan in place of a secret. Only the driver has a
// [SecretResolver], and [Adaptor.WriteSecret] sends the value to a device. The
// package has [EnvSecretResolver], [DotEnvSecretResolver],
// [KeyValueSecretResolver], [ArgumentSecretResolver] and [ChainSecretResolver].
//
// Use [Adaptor.Tmsh] to read any component of tmsh, and [Adaptor.TmshWriter] to
// change a device through it.
//
// To send the requests to a device with your own [net/http.RoundTripper], use
// [RESTOver] and import the package native, which needs cgo.
//
// [Client.PlanApplication] plans the stages of a release. [Client.PlanDeclared]
// plans a change to an application of the Declarative API.
// [Client.ReplayProfile] and [Client.DisassembleProfile] decode profiler
// captures.
//
// Use [Client.Invoke] for an operation of the binding protocol that has no
// typed method.
package bigip
