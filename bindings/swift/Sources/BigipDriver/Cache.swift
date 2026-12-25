// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip

/// Keeps the answers of a driver, in memory only. A load can then give data that is not new, which is your
/// choice. It gives no kept answer to a transaction, a readback, an adoption or a recovery, and it keeps no
/// secret and no archive. A write of the adaptor empties it.
///
/// ```swift
/// let driver = try CachedDriver(DriverList([rest, tmsh]), maxAge: .seconds(300))
/// ```
public final class CachedDriver: Driver, @unchecked Sendable {
    /// The driver behind the cache.
    public let driver: Driver
    /// The longest time to keep an answer.
    public let maxAge: Duration
    /// The approximate limit of the memory.
    public let maxBytes: Int

    /// - Parameters:
    ///   - driver: Any driver, also a list or another cache.
    ///   - maxAge: The longest time to keep an answer.
    ///   - maxBytes: The approximate limit of the memory. The oldest answers go first.
    public init(_ driver: Driver, maxAge: Duration, maxBytes: Int = 64 << 20) throws(BigipError) {
        guard maxBytes > 0 else { throw BigipError.argument("maxBytes must be positive") }
        var options = bigip_cache_options(max_age_ms: try milliseconds(maxAge), max_bytes: maxBytes)
        self.driver = driver
        self.maxAge = maxAge
        self.maxBytes = maxBytes
        try super.init { bigip_driver_cached(driver.handle.pointer, &options, $0, $1) }
    }
}

/// Makes one driver from drivers that reach the same device, in order. A read uses the first driver that
/// answers, and the next one gives the fields that the first does not give. A write goes through the first
/// driver that can carry it. The list makes sure that all of them reach one device.
public final class DriverList: Driver, @unchecked Sendable {
    /// The drivers of the list, in order.
    public let members: [Driver]

    /// - Parameter drivers: The drivers in order, also caches or other lists.
    public init(_ drivers: [Driver]) throws(BigipError) {
        guard !drivers.isEmpty else { throw BigipError.argument("a list of drivers needs a driver") }
        members = drivers
        let pointers = drivers.map { Optional($0.handle.pointer) }
        try super.init { bigip_driver_list(pointers, pointers.count, $0, $1) }
    }
}

/// An age for the library. A part of a millisecond counts as one, so that only zero is zero.
package func milliseconds(_ age: Duration) throws(BigipError) -> UInt64 {
    guard age >= .zero else { throw BigipError.argument("the age must not be negative") }
    let (seconds, attoseconds) = age.components
    let part = (attoseconds + 999_999_999_999_999) / 1_000_000_000_000_000
    let (whole, tooLong) = UInt64(seconds).multipliedReportingOverflow(by: 1000)
    return tooLong ? .max - 1 : whole + UInt64(part)
}
