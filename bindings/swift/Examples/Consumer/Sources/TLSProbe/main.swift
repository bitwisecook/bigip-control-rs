// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import Darwin
import Foundation

private struct FixtureFailure: Error {
    let message: String
}

private func require(_ condition: @autoclosure () -> Bool, _ message: String) throws {
    if !condition() { throw FixtureFailure(message: message) }
}

private func expect(
    _ code: String, _ operation: () async throws -> TLSHandshake.Observation
) async throws {
    do {
        _ = try await operation()
    } catch let error as BigipError {
        try require(error.detail.code == code, "unexpected TLS failure: \(error)")
        return
    }
    throw FixtureFailure(message: "expected TLS failure \(code)")
}

/// Accept TCP into the backlog without processing the handshake.
private func stalledListener() throws -> (Int32, String) {
    let listener = socket(AF_INET, SOCK_STREAM, 0)
    try require(listener >= 0, "could not open a loopback listener")
    do {
        var address = sockaddr_in(sin_len: UInt8(MemoryLayout<sockaddr_in>.size),
                                  sin_family: sa_family_t(AF_INET), sin_port: 0,
                                  sin_addr: in_addr(s_addr: inet_addr("127.0.0.1")),
                                  sin_zero: (0, 0, 0, 0, 0, 0, 0, 0))
        var length = socklen_t(MemoryLayout<sockaddr_in>.size)
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(listener, $0, length) }
        }
        try require(bound == 0 && listen(listener, 1) == 0, "could not bind a loopback listener")
        let named = withUnsafeMutablePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(listener, $0, &length) }
        }
        try require(named == 0, "could not read the loopback address")
        return (listener, "127.0.0.1:\(UInt16(bigEndian: address.sin_port))")
    } catch {
        close(listener)
        throw error
    }
}

// Do a TLS handshake with a local test server, and examine the certificate that it serves.
private func run() async throws {
    try require(CommandLine.arguments.count == 4, "expected endpoint and two public PEM roots")
    try require(ProcessInfo.processInfo.environment["PATH"] == "", "probe should run with an empty PATH")
    let endpoint = CommandLine.arguments[1]
    let roots = Data(CommandLine.arguments[2].utf8)
    let unrelated = Data(CommandLine.arguments[3].utf8)
    let now = Int64(Date().timeIntervalSince1970)
    // Do the handshake with a server name, and without one. A server can give another certificate
    // for each.
    let named = try await TLSHandshake.probe(endpoint, verificationName: "localhost", sni: .send,
                                             caPEM: roots, timeout: .seconds(3))
    let fallback = try await TLSHandshake.probe(endpoint, verificationName: "localhost", sni: .omit,
                                                 caPEM: roots, timeout: .seconds(3))
    try require(named.sni == .send && fallback.sni == .omit, "unexpected SNI mode")
    // The result has the end point, the verified name and the time.
    for observed in [named, fallback] {
        try require(observed.endpoint == endpoint && observed.verifiedName == "localhost", "unexpected peer")
        try require(observed.startedAt.unixSeconds >= now &&
                    observed.startedAt.unixSeconds <= Int64(Date().timeIntervalSince1970) &&
                    observed.startedAt.nanoseconds < 1_000_000_000, "unexpected start time")
    }
    try require(named.trustRootsSHA256.count == 32 && named.trustRootsSHA256 == fallback.trustRootsSHA256,
                "unexpected trust roots")
    // This server has one certificate for both.
    try require(!named.leafDER.isEmpty && named.leafDER == fallback.leafDER, "unexpected serving leaf")

    // A wrong root or a wrong name is an error, and not a result.
    try await expect("bigip.transport.certificate") {
        try await TLSHandshake.probe(endpoint, verificationName: "wrong.example", sni: .omit,
                                     caPEM: roots, timeout: .seconds(3))
    }
    try await expect("bigip.transport.certificate") {
        try await TLSHandshake.probe(endpoint, verificationName: "localhost", sni: .omit,
                                     caPEM: unrelated, timeout: .seconds(3))
    }
    try await expect("bigip.c.argument") {
        try await TLSHandshake.probe("localhost:443", verificationName: "localhost", sni: .send,
                                     caPEM: roots, timeout: .seconds(3))
    }

    // The library refuses a time limit that is too short and a name with a zero in it.
    try await expect("bigip.swift.argument") {
        try await TLSHandshake.probe(endpoint, verificationName: "localhost", sni: .send,
                                     caPEM: roots, timeout: .microseconds(100))
    }
    try await expect("bigip.swift.argument") {
        try await TLSHandshake.probe(endpoint, verificationName: "localhost\0other", sni: .send,
                                     caPEM: roots, timeout: .seconds(3))
    }

    // This server accepts the connection, but it does not answer. The time limit stops the probe.
    let (listener, stalled) = try stalledListener()
    defer { close(listener) }
    try await expect("bigip.tls.probe-timeout") {
        try await TLSHandshake.probe(stalled, verificationName: "localhost", sni: .send,
                                     caPEM: roots, timeout: .milliseconds(100))
    }

    // Cancellation before dispatch must not create another connection to the fixture.
    let (gate, start) = AsyncStream<Void>.makeStream()
    let cancelled = Task {
        for await _ in gate { break }
        return try await TLSHandshake.probe(endpoint, verificationName: "localhost", sni: .send,
                                            caPEM: roots, timeout: .seconds(3))
    }
    cancelled.cancel()
    start.finish()
    do {
        _ = try await cancelled.value
        throw FixtureFailure(message: "a cancelled probe reached the listener")
    } catch is CancellationError {}

    FileHandle.standardOutput.write(named.trustRootsSHA256)
    FileHandle.standardOutput.write(named.leafDER)
}

do {
    try await run()
} catch {
    FileHandle.standardError.write(Data("\(error)\n".utf8))
    exit(1)
}
