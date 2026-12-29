// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip

/// A driver of the adaptor. A `ConnectedDriver` uses a connection. A `CachedDriver` and a `DriverList` use
/// other drivers. `Adaptor.open` takes one driver or a list of drivers for each authority. The options of a
/// driver do not change after the make.
public class Driver: DriverOrder, @unchecked Sendable {
    // The library makes a driver safe to share between threads, and the options are set once.
    package let handle: Handle

    package init(
        make: (UnsafeMutablePointer<OpaquePointer?>, UnsafeMutablePointer<OpaquePointer?>) -> bigip_result
    ) throws(BigipError) {
        handle = Handle(try BigipErrors.make(make), free: bigip_driver_free)
    }

    /// This driver alone.
    public var drivers: [Driver] { [self] }
}

/// A driver over a connection: `RestDriver`, `TmshDriver`, `TmctlDriver` or `ArchiveDriver`. A driver keeps
/// its connection.
public class ConnectedDriver: Driver, @unchecked Sendable {
    /// The connection of the driver.
    public let connection: Connection
    /// The name of the driver, or nil for the name of the type, such as `rest`. A device cannot have two
    /// drivers with one name. The name is the source of each fact, and the journal keeps it for a recovery.
    public let name: String?

    package init(
        _ connection: Connection, name: String?,
        _ make: (OpaquePointer?, UnsafeMutablePointer<OpaquePointer?>, UnsafeMutablePointer<OpaquePointer?>)
            -> bigip_result
    ) throws(BigipError) {
        self.connection = connection
        self.name = name
        try super.init { make(connection.handle.pointer, $0, $1) }
        if let name {
            try attempt { bigip_driver_set_name(handle.pointer, name, $0) }
        }
    }

    func set(tmui: TmuiDriver?) throws(BigipError) {
        guard let tmui else { return }
        try attempt { bigip_driver_set_tmui(handle.pointer, tmui.handle.pointer, $0) }
    }
}

/// The iControl REST driver, for reads and writes.
public final class RestDriver: ConnectedDriver, @unchecked Sendable {
    /// - Parameter tmui: The tmui driver of the same device, for the items that only the
    ///   Configuration utility writes.
    /// - Parameter name: A name other than `rest`, for a second driver of this type.
    public init(_ connection: Connection, tmui: TmuiDriver? = nil, name: String? = nil) throws(BigipError) {
        try super.init(connection, name: name) { bigip_driver_rest($0, $1, $2) }
        try set(tmui: tmui)
    }
}

/// The tmsh driver, for reads and writes.
public final class TmshDriver: ConnectedDriver, @unchecked Sendable {
    /// - Parameters:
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
public final class TmctlDriver: ConnectedDriver, @unchecked Sendable {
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
public final class ArchiveDriver: ConnectedDriver, @unchecked Sendable {
    /// - Parameters:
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

/// The drivers of one authority, in order: one driver, or a list such as
/// `[try TmshDriver(ssh), try RestDriver(https)]`. A read uses the next driver only when the one
/// before it did not send. A write goes through the first driver that carries the whole change;
/// when none does, it runs as ordered groups, which need `Transaction.acceptOrdered()`. A live
/// list can include tmctl for statistics alongside REST and tmsh configuration drivers.
public protocol DriverOrder: Sendable {
    /// The drivers, in order.
    var drivers: [Driver] { get }
}

extension Array: DriverOrder where Element == Driver {
    /// The drivers of the list, in order.
    public var drivers: [Driver] { self }
}
