// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package bigip reads and coordinates BIG-IP configuration with typed Go values.
// Install bigip-control-bridge on PATH or set [Client.Executable] explicitly.
// Calls take contexts so a cancelled request stops its bridge process.
//
// Bind [Adaptor] to an archive or connected driver to follow virtual servers,
// pools, monitors and DNS objects. Use [Estate] to preview or preflight those
// authorities and exercise fixture deployment. [Client.PlanApplication] plans
// staged release allocations over an estate. [Client.ReplayProfile] and
// [Client.DisassembleProfile] return typed captures and bytecode.
//
// Use [Client.Invoke] for direct access to the versioned binding protocol.
package bigip
