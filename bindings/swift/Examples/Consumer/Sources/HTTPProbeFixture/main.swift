// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import Foundation

private struct FixtureFailure: Error {
    let message: String
}

private func require(_ condition: @autoclosure () -> Bool, _ message: String) throws {
    if !condition() { throw FixtureFailure(message: message) }
}

private func expect(_ code: String, _ operation: () async throws -> HTTPProbe.Evidence) async throws {
    do {
        _ = try await operation()
    } catch let error as BigipError {
        try require(error.detail.code == code, "unexpected HTTP probe failure: \(error)")
        return
    }
    throw FixtureFailure(message: "expected HTTP probe failure \(code)")
}

// Send one HTTPS request to a local test server, and examine the evidence. Then show which
// requests the library refuses.
private func run() async throws {
    try require(CommandLine.arguments.count == 3, "expected endpoint and public PEM root")
    try require(ProcessInfo.processInfo.environment["PATH"] == "", "probe should run with an empty PATH")
    let address = CommandLine.arguments[1]
    guard let endpoint = HTTPProbe.SocketAddress(address) else {
        throw FixtureFailure(message: "invalid fixture address")
    }
    // An end point is an address and a port. A DNS name is not permitted here, because the probe
    // must know which server it reaches.
    let scoped = HTTPProbe.SocketAddress("[fe80::a%2]:443")
    try require(scoped?.description == "[fe80::a%2]:443" && scoped?.scopeID == 2, "lost IPv6 socket scope")
    try require(HTTPProbe.SocketAddress("localhost:443") == nil, "socket parser accepted DNS")
    try require(HTTPProbe.SocketAddress("127.0.0.1:0") == nil, "socket parser accepted port zero")

    let roots = Data(CommandLine.arguments[2].utf8)
    // The caller gives the address, the name in the certificate, and the host name of the request.
    @Sendable func request(
        authority: String = "localhost", resource: String = "/health?view=short",
        pin: Data? = nil, timeout: Duration = .seconds(3)
    ) -> HTTPProbe.Request {
        HTTPProbe.Request(endpoint: endpoint, authority: authority, vantage: "fixture", scopeRevision: "scope-v1",
                          resource: resource, httpHost: "service.test", trust: .tls(caPEM: roots, leafSHA256: pin),
                          timeout: timeout)
    }

    let before = Int64(Date.now.timeIntervalSince1970)
    // Send the request. The evidence has the two ends of the connection, the time and the
    // response.
    let evidence = try await HTTPProbe.observe(request())
    try require(evidence.vantage == "fixture" && evidence.scopeRevision == "scope-v1", "unexpected probe scope")
    try require(evidence.endpoint == endpoint && evidence.peer == endpoint && evidence.local != nil,
                "unexpected endpoint evidence")
    try require(evidence.authority == "localhost" && evidence.httpHost == "service.test" &&
                evidence.resource == "/health?view=short", "incorrect request projection")
    try require(evidence.startedAt.unixSeconds >= before && evidence.startedAt.nanoseconds < 1_000_000_000 &&
                evidence.headersElapsed > .zero, "missing probe time")
    try require(evidence.observedProtocol == .http11 && evidence.requestedProtocol == .http11 &&
                evidence.method == .head && evidence.status == 302, "unexpected response")
    // The library removes headers that can have private data, for example a cookie.
    try require(evidence.headers.contains { $0.name == "server-timing" && $0.value == "backend;dur=2" } &&
                !evidence.headers.contains { $0.name == "location" || $0.name == "set-cookie" }, "unsafe headers")
    // The evidence has the digest of the certificate and that of the trusted roots.
    guard let verified = evidence.verified, let rootDigest = verified.rootsSHA256 else {
        throw FixtureFailure(message: "missing TLS evidence")
    }
    try require(verified.name == "localhost" && verified.leafSHA256.count == 32 && rootDigest.count == 32,
                "bad certificate fingerprint")

    // Another certificate, another name, a resource with a host, and a very short time are
    // refused.
    var wrong = verified.leafSHA256
    wrong[wrong.startIndex] ^= 1
    try await expect("bigip.http.probe-leaf") {
        try HTTPProbe.observeBlocking(request(pin: wrong))
    }
    try await expect("bigip.http.probe-tls") {
        try await HTTPProbe.observe(request(authority: "other.test"))
    }
    try await expect("bigip.http.probe-argument") {
        try HTTPProbe.observeBlocking(request(resource: "//other.test"))
    }
    try await expect("bigip.swift.argument") {
        try await HTTPProbe.observe(request(timeout: .microseconds(100)))
    }

    // Cancel a task before its probe starts. The server then gets no request.
    let (gate, start) = AsyncStream<Void>.makeStream()
    let cancelled = Task {
        for await _ in gate { break }
        return try await HTTPProbe.observe(request())
    }
    cancelled.cancel()
    start.finish()
    do {
        _ = try await cancelled.value
        throw FixtureFailure(message: "a cancelled probe reached the listener")
    } catch is CancellationError {}

    FileHandle.standardOutput.write(verified.leafSHA256)
    FileHandle.standardOutput.write(rootDigest)
}

do {
    try await run()
} catch {
    FileHandle.standardError.write(Data("\(error)\n".utf8))
    exit(1)
}
