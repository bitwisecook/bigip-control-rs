// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip

/// A driver over a connection: `RestDriver`, `TmshDriver`, `TmctlDriver` or `ArchiveDriver`. `Adaptor.open`
/// takes one driver or a list of drivers for each authority. A driver keeps its connection, and
/// its options do not change after the make.
public class Driver: DriverOrder, @unchecked Sendable {
    // The library makes a driver safe to share between threads, and the options are set once.
    package let handle: Handle
    /// The connection of the driver.
    public let connection: Connection

    package init(
        _ connection: Connection,
        _ make: (OpaquePointer?, UnsafeMutablePointer<OpaquePointer?>, UnsafeMutablePointer<OpaquePointer?>)
            -> bigip_result
    ) throws(BigipError) {
        let pointer = try BigipErrors.make { make(connection.handle.pointer, $0, $1) }
        handle = Handle(pointer, free: bigip_driver_free)
        self.connection = connection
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
    public init(_ connection: Connection, tmui: TmuiDriver? = nil) throws(BigipError) {
        try super.init(connection) { bigip_driver_rest($0, $1, $2) }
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
    public init(_ connection: Connection, tmui: TmuiDriver? = nil, asm: Connection? = nil, shell: Connection? = nil)
        throws(BigipError)
    {
        try super.init(connection) { bigip_driver_tmsh($0, $1, $2) }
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
    public init(_ connection: Connection) throws(BigipError) {
        try super.init(connection) { bigip_driver_tmctl($0, $1, $2) }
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
    public init(_ connection: Connection, format: ArchiveFormat? = nil, passphrase: SecretToken? = nil)
        throws(BigipError)
    {
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        let name = arena.optionalCString(format?.rawValue)
        let token = arena.buffer(
            passphrase.map {
                [
                    bigip_secret_token(
                        secret: arena.cString($0.secret), source: arena.optionalCString($0.source),
                        version: arena.optionalCString($0.version))
                ]
            } ?? [])
        try super.init(connection) { bigip_driver_archive_with_options($0, name, token, $1, $2) }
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
