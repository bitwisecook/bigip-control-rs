// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

/// The transport to one authority: HTTPS, SSH, a file, bytes, the fixture device, or your
/// `Exchange`. Give it to a driver. It holds no password: at each login it asks the credentials
/// function of `Providers`. A make does no I/O.
///
/// ```swift
/// let https = try Connection.https("bigip.example:443", account: "admin")
/// let adaptor = try await Adaptor.open(["east-a": try RestDriver(https)], providers: providers)
/// ```
public final class Connection: Sendable {
    package let handle: Handle

    private init(_ pointer: OpaquePointer) {
        handle = Handle(pointer, free: bigip_connection_free)
    }

    /// HTTPS to a management authority, such as `bigip.example:443`, for one account.
    public static func https(_ authority: String, account: String, verifyTLS: Bool = true)
        throws(BigipError) -> Connection
    {
        Connection(try make { bigip_connection_https(authority, account, verifyTLS, $0, $1) })
    }

    /// SSH to an authority, such as `bigip.example` or `bigip.example:2222`, for one account, with
    /// an OpenSSH known-hosts file. The first connection to a new host records its key; a changed
    /// key fails.
    public static func ssh(_ authority: String, account: String, knownHosts: String)
        throws(BigipError) -> Connection
    {
        Connection(try make { bigip_connection_ssh(authority, account, knownHosts, $0, $1) })
    }

    /// The device shell and tmsh through the iControl REST driver of an HTTPS connection.
    public static func shellOverRest(_ https: Connection) throws(BigipError) -> Connection {
        Connection(try make { bigip_connection_shell_over_rest(https.handle.pointer, $0, $1) })
    }

    /// The `/mgmt/tm/asm` routes through the device shell of a connection, for the `asm` option of
    /// a tmsh driver.
    public static func asmShell(_ shell: Connection) throws(BigipError) -> Connection {
        Connection(try make { bigip_connection_asm_shell(shell.handle.pointer, $0, $1) })
    }

    /// A local file, such as a UCS or an SCF. It is read when a driver asks.
    public static func file(_ path: String) throws(BigipError) -> Connection {
        Connection(try make { bigip_connection_file(path, $0, $1) })
    }

    /// Bytes in memory, such as an archive, with a name for provenance. The connection keeps a copy.
    public static func bytes(name: String, content: [UInt8]) throws(BigipError) -> Connection {
        try content.withUnsafeBufferPointer { buffer throws(BigipError) in
            let bytes = bigip_bytes(data: buffer.baseAddress, length: buffer.count)
            return Connection(try make { bigip_connection_bytes(name, bytes, $0, $1) })
        }
    }

    /// The fixture device, for tests: iControl REST and tmsh.
    public static func fixture(_ device: FixtureDevice) throws(BigipError) -> Connection {
        Connection(try make { bigip_connection_fixture(device.handle, $0, $1) })
    }

    /// iControl REST through your exchange, which adds the credentials itself.
    public static func exchange(_ exchange: some Exchange) throws(BigipError) -> Connection {
        let native = try cExchange(exchange)
        defer { bigip_exchange_free(native) }
        return Connection(try make { bigip_connection_exchange(native, $0, $1) })
    }

    /// iControl REST through a function that sends one request. Set `verifiesTLS` only if it
    /// verifies the certificate of the appliance.
    public static func exchange(
        verifiesTLS: Bool = false, _ send: @escaping @Sendable (Request) async throws -> Response
    ) throws(BigipError) -> Connection {
        try exchange(ExchangeFunction(verifiesTLS: verifiesTLS, send))
    }

    /// A copy for another account. A driver reads the roles of the account at the first qualify,
    /// and refuses what they do not permit. HTTPS and SSH log in as it.
    public func withAccount(_ account: String) throws(BigipError) -> Connection {
        Connection(try make { bigip_connection_with_account(handle.pointer, account, $0, $1) })
    }
}
