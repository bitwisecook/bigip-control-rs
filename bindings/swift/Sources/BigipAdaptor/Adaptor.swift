// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipDriver
import BigipErrors
import BigipTransport
import CBigip

/// Selects a driver and a journal context for each authority.
///
/// Import `BigipAdaptor` to open the adaptor, get a ``Device`` or recover
/// an admitted ``Run``. Import `BigipDriver` to select the native driver
/// and `BigipTransport` to create its connection.
///
/// ## Select a device
///
/// Await ``open(_:providers:)`` to open the adaptor. Call
/// ``device(_:)`` to select one authority. Selection is synchronous.
/// Call the device's async load to read through its driver.
///
/// ## Recover a request
///
/// Set up a durable journal when you need to recover across processes.
/// Keep the run ID after admission. Use ``run(_:)`` with that ID and
/// read its outcome before you plan another change. Dropping the last
/// adaptor reference closes the adaptor.
///
/// [Run the complete Swift fixture](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/core-workflow.html).
/// [See where the adaptor fits in the management stack](https://bitwisecook.github.io/bigip-control-rs/docs/design/layers.html#the-adaptor).
public final class Adaptor: Sendable {
    let handle: Handle

    private init(handle: Handle) {
        self.handle = handle
    }

    /// Opens an adaptor for the drivers, keyed by authority: one driver, or a list in order.
    ///
    /// ```swift
    /// let lab = try Connection.fixture(device)
    /// let adaptor = try await Adaptor.open(["east-a": [try TmshDriver(lab), try RestDriver(lab)]])
    /// ```
    public static func open(_ drivers: [String: any DriverOrder], providers: Providers = .inMemory)
        async throws -> Adaptor
    {
        try await offThePool { call in
            let driverHandle = Handle(bigip_drivers_new(), free: bigip_drivers_free)
            for authority in drivers.keys.sorted() {
                let order = drivers[authority]!.drivers
                guard !order.isEmpty else {
                    throw BigipError.argument("\(authority) has no driver")
                }
                for driver in order {
                    try withExtendedLifetime(driver) { () throws(BigipError) in
                        try attempt { bigip_drivers_add(driverHandle.pointer, authority, driver.handle.pointer, $0) }
                    }
                }
            }
            let providerHandle = try cProviders(providers)
            let adaptor = try make { bigip_adaptor_open(driverHandle.pointer, providerHandle.pointer, call, $0, $1) }
            return Adaptor(handle: Handle(adaptor, free: bigip_adaptor_free))
        }
    }

    /// The device of an authority. No I/O.
    public func device(_ authority: String) throws(BigipError) -> Device {
        let device = try make { bigip_adaptor_device(handle.pointer, authority, $0, $1) }
        return Device(handle: Handle(device, free: bigip_device_free))
    }

    /// Finds a run by its ID, from this or another process.
    public func run(_ id: String) async throws -> Run {
        let handle = self.handle
        return try await offThePool { call in
            Run(handle: Handle(try make { bigip_adaptor_run(handle.pointer, id, call, $0, $1) }, free: bigip_run_free))
        }
    }

    /// Await this call to continue unfinished runs for this adaptor's writable devices.
    /// Recovery can also clear locks and fences left by finished runs.
    /// For one known run, use ``run(_:)`` and ``Run/outcome()``.
    ///
    /// [Run the journal recovery fixture](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/errors-and-recovery.html#rehearse-a-lost-reply).
    public func recover() async throws -> [RunStatus] {
        let handle = self.handle
        return try await offThePool { call in
            let statuses = try make { bigip_adaptor_recover(handle.pointer, call, $0, $1) }
            defer { bigip_run_statuses_free(statuses) }
            return (0..<bigip_run_statuses_count(statuses)).compactMap { index in
                bigip_run_statuses_at(statuses, index).map { RunStatus(borrowing: $0) }
            }
        }
    }
}
