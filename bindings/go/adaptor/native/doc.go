// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package native is the front door of the adaptor layer, in this process: open
// an adaptor, get the device of an authority, load objects into a view, and
// change them through a transaction, which gives a durable run and its outcome.
//
//	https, err := native.HTTPS("bigip.example:443", "deploy", native.TLSOptions{})
//	adaptor, err := native.OpenDrivers(ctx, map[string]native.Driver{"east-a": native.RestDriver{Connection: https}},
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
// so a program that opens an adaptor does not compile.
//
// # Connections and drivers
//
// A [Connection] is the transport to one authority: [HTTPS], [SSH],
// [ShellOverREST], [ASMShell], [File], [Bytes], [Fixture], or [Exchange] for
// your own exchange. It holds no password: at each login the driver asks
// [Providers.Credentials]. A driver takes a connection: [RestDriver],
// [TmshDriver] or [ArchiveDriver]. A [TmuiDriver] is an option of a REST or a
// tmsh driver. [OpenDrivers] takes one driver per authority. [NewListDriver]
// sets an ordered composition and [NewCachedDriver] wraps a driver in a read
// cache. [Device.LoadKept] explicitly permits recent observations. [Device.Load]
// and operations that protect a write read fresh evidence. Existing programs
// can continue to pass [Drivers] to [Open].
//
// For example, give the adaptor one driver that combines a REST driver and
// a tmsh driver for the same device:
//
//	ordered := native.NewListDriver(native.Ordered, rest, tmsh)
//	cached := native.NewCachedDriver(ordered, native.CacheOptions{
//	    MaxAge: time.Second, MaxBytes: 1 << 20,
//	})
//	adaptor, err := native.OpenDrivers(ctx, map[string]native.Driver{"east-a": cached}, providers)
//
// [The driver diagram] shows the selection rule and cache between the
// adaptor and the device. Call [Device.LoadKept] for a display that accepts
// an earlier observation. Call [Device.Load] when it needs a fresh view.
//
// # Waits
//
// Native calls are synchronous for the caller. A [context.Context] limits the
// wait when the method accepts one. A [WaitError] unwraps to the context error,
// so errors.Is(err, context.DeadlineExceeded) works. A context that ended
// before the call prevents new work. After admission the run continues.
// [Run.Stop] requests a stop at the next safe point. Use goroutines for
// concurrency.
//
// Each wait has a call of the library. The deadline of the context is its
// limit, and the end of the context cancels it, so the C call returns at once on
// the goroutine of the wait. A context with no deadline and no Done channel,
// such as context.Background(), runs the work in line, with no limit.
//
// # Resume an admitted transaction
//
// Save the request ID before [Transaction.Submit] or [Transaction.Commit].
// Submit returns a run after admission. Commit also waits for its outcome.
// A [WaitError] can include the run ID. When a run has been admitted,
// [Transaction.Run] can give the same run while you still have the transaction.
//
// To resume from another process, open the same durable [journal] with the same
// authority setup. Use [Adaptor.Run] with the run ID, or [Adaptor.RunForRequest]
// with the request ID. Use a fresh context. [Run.Status] reads the journal;
// [Run.Outcome] continues the existing run or returns its outcome. Use
// [Run.Stop] when you want to request a safe stop.
//
// The [recovery guide] shows the same sequence with a linked execution diagram
// and an offline fixture that loses the reply to one commit.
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
//
// [journal]: https://bitwisecook.github.io/bigip-control-rs/python-api/glossary.html#term-Journal
// [recovery guide]: https://bitwisecook.github.io/bigip-control-rs/bindings/go/docs/errors-and-recovery.html#find-the-admitted-run
// [The driver diagram]: https://bitwisecook.github.io/bigip-control-rs/docs/design/api/adaptor.html#driver-composition-diagram
package native
