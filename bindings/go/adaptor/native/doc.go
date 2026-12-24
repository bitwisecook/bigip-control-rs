// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package native is the front door of the adaptor layer, in this process: open
// an adaptor, get the device of an authority, load objects into a view, and
// change them through a transaction, which gives a durable run and its outcome.
//
//	https, err := native.HTTPS("bigip.example:443", "deploy", native.TLSOptions{})
//	adaptor, err := native.Open(ctx, native.Drivers{"east-a": {native.RestDriver{Connection: https}}},
//		native.Providers{Credentials: password})
//	device, err := adaptor.Device("east-a")
//	pool, err := device.Key("ltm/pool", "/P/checkout")
//	view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{pool}})
//	tx, err := device.Transaction("change-1")
//	err = tx.Set(pool, []string{"members", "/P/web1:8443", "ratio"}, native.Integer(5))
//	outcome, err := tx.Commit(ctx)
//
// The package needs cgo, a C compiler and libbigip-control.a. It finds the
// library in its own folder, or in a folder of CGO_LDFLAGS. Without cgo the package has only the value types,
// so a program that opens an adaptor does not compile. The bridge cannot hold a
// session, a transaction or a run, so no call of this package works through it.
//
// # Connections and drivers
//
// A [Connection] is the transport to one authority: [HTTPS], [SSH],
// [ShellOverREST], [ASMShell], [File], [Bytes], [Fixture], or [Exchange] for
// your own exchange. It holds no password: at each login the driver asks
// [Providers.Credentials]. A driver takes a connection: [RestDriver],
// [TmshDriver] or [ArchiveDriver]. A [TmuiDriver] is an option of a REST or a
// tmsh driver. [Drivers] give each authority one driver or more, in order.
//
// # Waits
//
// Go has no async form. Each call that does I/O blocks, and takes a
// [context.Context]. The end of the context ends the wait, and never the run.
// Then the call returns a [*WaitError], which unwraps to the error of the
// context, so errors.Is(err, context.DeadlineExceeded) works. A context that
// ended before the call starts no work, and sends nothing. A run that was
// admitted continues: [Transaction.Run] gives it, and [Run.Outcome] waits for it
// again. [Run.Stop] is the one way to stop a run. Use goroutines for
// concurrency.
//
// Each wait has a call of the library. The deadline of the context is its
// limit, and the end of the context cancels it, so the C call returns at once on
// the goroutine of the wait. A context with no deadline and no Done channel,
// such as context.Background(), runs the work in line, with no limit.
//
// # Handles
//
// [Connection], [Adaptor], [Device], [Transaction], [Prepared], [Run], [Outcome]
// and [FixtureDevice] hold memory of the library. Call Close when you no longer
// need one. A program that ends without the Close of its [Adaptor], or of the
// [Connection] of a driver that it used alone, leaves the token of its login on the
// device: [LogOut] gives back what is left. A finaliser frees a handle that you forgot,
// and does not wait for I/O. A handle that another handle gave stays usable after
// Close of its parent. A [View] and a [Preview] are Go values: they never change,
// and access does no I/O.
//
// # Callbacks
//
// Your exchange (a transport.Exchange), your secret resolver and your
// [CredentialsFunc] run in a goroutine of their own for each call. A panic or
// runtime.Goexit in them never crosses the library: the call settles one time,
// with no answer. The registration holds them with a
// runtime/cgo.Handle until the library frees its last copy.
//
// # Errors
//
// A failure is an error of the taxonomy of the package bigip: a [*bigip.Error],
// a [*bigip.RefusedError], a [*bigip.InDoubtError] or a [*bigip.PartialError].
// Use errors.Is with a sentinel such as bigip.ErrStale, and [bigip.Retryable].
package native
