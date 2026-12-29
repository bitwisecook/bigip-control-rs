// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip

/// One driver for an adaptor authority.
///
/// A driver can be a connection-backed leaf, a ``ListDriver``, or a ``CachedDriver``.
/// The native handle retains its inputs. Pass the driver to `Adaptor.open(drivers:providers:)`.
///
/// [See how driver trees select routes](https://bitwisecook.github.io/bigip-control-rs/docs/design/api/adaptor.html#trees-of-drivers).
public class AdaptorDriver: @unchecked Sendable {
    package let handle: Handle

    package init(_ pointer: OpaquePointer) {
        handle = Handle(pointer, free: bigip_driver_free)
    }
}

/// A driver over a connection. Configure the leaf when you create it.
public class Driver: AdaptorDriver, DriverOrder, @unchecked Sendable {
    /// The connection of the driver.
    public let connection: Connection
    /// The name of the driver, or nil for the name of the type, such as `rest`. Views give it as the source,
    /// and the journal keeps it for a recovery. Two drivers of a device need two names.
    public let name: String?

    package init(
        _ connection: Connection, name: String?,
        _ make: (OpaquePointer?, UnsafeMutablePointer<OpaquePointer?>, UnsafeMutablePointer<OpaquePointer?>)
            -> bigip_result
    ) throws(BigipError) {
        let pointer = try BigipErrors.make { make(connection.handle.pointer, $0, $1) }
        self.connection = connection
        self.name = name
        super.init(pointer)
        if let name {
            guard !name.utf8.contains(0) else { throw BigipError.argument("a driver name must not contain NUL") }
            try attempt { bigip_driver_set_name(handle.pointer, name, $0) }
        }
    }

    /// This driver alone.
    public var drivers: [Driver] { [self] }

    func set(tmui: TmuiDriver?) throws(BigipError) {
        guard let tmui else { return }
        try attempt { bigip_driver_set_tmui(handle.pointer, tmui.handle.pointer, $0) }
    }
}

/// The iControl REST driver, for reads and writes.
public final class RestDriver: Driver, @unchecked Sendable {
    /// - Parameter connection: The iControl REST connection to the device.
    /// - Parameter tmui: The tmui driver of the same device, for the items that only the
    ///   Configuration utility writes.
    /// - Parameter name: A name other than `rest`, for a second driver of this type.
    public init(_ connection: Connection, tmui: TmuiDriver? = nil, name: String? = nil) throws(BigipError) {
        try super.init(connection, name: name) { bigip_driver_rest($0, $1, $2) }
        try set(tmui: tmui)
    }
}

/// The tmsh driver, for reads and writes.
public final class TmshDriver: Driver, @unchecked Sendable {
    /// - Parameters:
    ///   - connection: The connection that carries tmsh commands to the device.
    ///   - tmui: The tmui driver of the same device, for the items that only the Configuration
    ///     utility writes.
    ///   - asm: A carrier of the `/mgmt/tm/asm` routes, such as `Connection.asmShell(_:)`.
    ///   - shell: A shell of the same device, for ZoneRunner.
    ///   - name: A name other than `tmsh`, for a second driver of this type.
    public init(
        _ connection: Connection, tmui: TmuiDriver? = nil, asm: Connection? = nil, shell: Connection? = nil,
        name: String? = nil
    ) throws(BigipError) {
        try super.init(connection, name: name) { bigip_driver_tmsh($0, $1, $2) }
        try set(tmui: tmui)
        if let asm {
            try attempt { bigip_driver_set_asm(handle.pointer, asm.handle.pointer, $0) }
        }
        if let shell {
            try attempt { bigip_driver_set_shell(handle.pointer, shell.handle.pointer, $0) }
        }
    }
}

/// The tmctl statistics driver over a shell. Use alongside a REST or tmsh configuration driver.
public final class TmctlDriver: Driver, @unchecked Sendable {
    /// - Parameter connection: The shell connection to the device.
    /// - Parameter name: A name other than `tmctl`, for a second driver of this type.
    public init(_ connection: Connection, name: String? = nil) throws(BigipError) {
        try super.init(connection, name: name) { bigip_driver_tmctl($0, $1, $2) }
    }
}

/// The format that an `ArchiveDriver` expects.
public enum ArchiveFormat: String, Sendable, CaseIterable {
    case scf, ucs, qkview
}

/// The archive driver (UCS, SCF or QKView), over a file or bytes: read-only.
public final class ArchiveDriver: Driver, @unchecked Sendable {
    /// - Parameters:
    ///   - connection: The file or byte source for the saved configuration.
    ///   - format: The expected format. Nil infers it.
    ///   - passphrase: The passphrase of an encrypted UCS. The resolver of the providers gives its
    ///     value when the first read opens the file.
    ///   - name: A name other than `archive`.
    public init(
        _ connection: Connection, format: ArchiveFormat? = nil, passphrase: SecretToken? = nil, name: String? = nil
    ) throws(BigipError) {
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        let expected = arena.optionalCString(format?.rawValue)
        let token = arena.buffer(
            passphrase.map {
                [
                    bigip_secret_token(
                        secret: arena.cString($0.secret), source: arena.optionalCString($0.source),
                        version: arena.optionalCString($0.version))
                ]
            } ?? [])
        try super.init(connection, name: name) { bigip_driver_archive_with_options($0, expected, token, $1, $2) }
    }
}

/// The selection rule for a ``ListDriver``.
public enum ListRule: Sendable {
    /// A read falls back only after the previous driver did not send. The first
    /// driver that can carry the whole change writes it. A transaction must accept
    /// ordered groups if the list has to split the change among drivers.
    case ordered

    fileprivate var native: bigip_list_rule {
        switch self {
        case .ordered: bigip_list_rule(BIGIP_LIST_ORDERED)
        }
    }
}

/// An ordered composition of drivers for the same authority.
///
/// Create the leaves first. Give the list to the adaptor as one driver.
/// See ``ListRule/ordered`` for fallback and the order of writes. Use
/// ``CachedDriver`` if the caller can reuse earlier observations.
///
/// ```swift
/// let ordered = try ListDriver([rest, tmsh], rule: .ordered)
/// let cached = try CachedDriver(ordered, maxAgeMilliseconds: 1_000)
/// ```
///
/// [Explore the shared driver diagram](https://bitwisecook.github.io/bigip-control-rs/docs/design/api/adaptor.html#driver-composition-diagram).
public final class ListDriver: AdaptorDriver, @unchecked Sendable {
    /// Retains the children in order. Construction performs no I/O.
    public init(_ children: [AdaptorDriver], rule: ListRule = .ordered) throws(BigipError) {
        let pointers = children.map { Optional($0.handle.pointer) }
        let pointer = try withExtendedLifetime(children) { () throws(BigipError) in
            try pointers.withUnsafeBufferPointer { buffer throws(BigipError) in
                try make { bigip_driver_list(buffer.baseAddress, buffer.count, rule.native, $0, $1) }
            }
        }
        super.init(pointer)
    }
}

/// A configuration cache over one driver, which can itself be a composition.
///
/// Read with `Device.loadKept` to accept a saved observation within both age
/// limits. `Device.load`, transaction baselines, qualification, readback and
/// recovery use fresh evidence.
///
/// [See the shared cache rules](https://bitwisecook.github.io/bigip-control-rs/docs/design/api/adaptor.html#caches).
public final class CachedDriver: AdaptorDriver, @unchecked Sendable {
    /// Retains the driver and applies the supplied age and approximate size limits.
    ///
    /// - Parameters:
    ///   - driver: The leaf or composition to wrap.
    ///   - maxAgeMilliseconds: The maximum age of a kept answer.
    ///   - maxBytes: The approximate memory limit in bytes.
    public init(_ driver: AdaptorDriver, maxAgeMilliseconds: UInt64, maxBytes: Int = 64 * 1024 * 1024)
        throws(BigipError)
    {
        guard maxBytes >= 0 else { throw BigipError.argument("cache size must not be negative") }
        var options = bigip_cache_options(max_age_ms: maxAgeMilliseconds, max_bytes: maxBytes)
        let pointer = try withExtendedLifetime(driver) { () throws(BigipError) in
            try make { bigip_driver_cached(driver.handle.pointer, &options, $0, $1) }
        }
        super.init(pointer)
    }
}

/// The tmui driver over an HTTPS connection. It is not a driver of the adaptor: give it to the
/// `tmui` option of a REST or tmsh driver.
public final class TmuiDriver: Sendable {
    package let handle: Handle
    /// The connection of the driver.
    public let connection: Connection

    public init(_ connection: Connection) throws(BigipError) {
        let pointer = try make { bigip_driver_tmui(connection.handle.pointer, $0, $1) }
        handle = Handle(pointer, free: bigip_driver_free)
        self.connection = connection
    }
}

/// The leaf order accepted by the original `Adaptor.open(_:providers:)` entry point.
/// Use ``ListDriver`` to compose drivers explicitly.
public protocol DriverOrder: Sendable {
    /// The drivers, in order.
    var drivers: [Driver] { get }
}

extension Array: DriverOrder where Element == Driver {
    /// The drivers of the list, in order.
    public var drivers: [Driver] { self }
}
