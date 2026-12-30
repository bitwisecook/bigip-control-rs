// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Foundation

enum Refusal: Error { case application, unexpected }

actor Evidence {
    private(set) var handles: [TLSHandshake.Connection] = []

    func add(_ socket: TLSHandshake.Connection) {
        handles.append(socket)
    }

    var last: TLSHandshake.Connection? { handles.last }
}

func requireInactive(_ socket: TLSHandshake.Connection) async throws {
    do {
        _ = try await socket.remaining()
        fatalError("a retired connection still admitted operations")
    } catch BigipError.invalid {
    }
}

precondition(ProcessInfo.processInfo.environment["PATH"] == "")
let arguments = CommandLine.arguments
precondition(arguments.count == 6)
let endpoint = arguments[1]
let ca = Data(arguments[2].utf8)
let other = Data(arguments[3].utf8)
let https = try Connection.https(arguments[4], account: "reader", ca: .file(arguments[5]))
let driver = try TmshDriver(Connection.shellOverRest(https))
let providers = Providers.journal("/dev/null/unused-read-journal").credentials { _, account in
    precondition(account == "reader")
    return "fixture"
}
let identity = TCPEvidence.Identity(member: "baseMac:02:00:00:00:00:01", version: "21.1.0.4", build: "0.0.3")
let sockets = Evidence()

let inspection = try await TLSHandshake.inspect(
    endpoint, verificationName: "localhost", sni: .send, caPEM: ca, timeout: .seconds(5)
) { socket -> TCPEvidence.Sample in
    await sockets.add(socket)
    precondition(socket.handshake.sni == .send && !socket.handshake.leafDER.isEmpty)
    precondition(socket.local.scopeID == 0 && socket.peer.scopeID == 0)
    precondition(socket.peer.ip + ":" + String(socket.peer.port) == endpoint)

    let started = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
    let nested = Task {
        defer { started.continuation.finish() }
        return try await TLSHandshake.inspect(
            endpoint, verificationName: "localhost", sni: .omit, caPEM: ca, timeout: .seconds(3)
        ) { inner in
            precondition(inner.local.port != socket.local.port)
            let budget = try await inner.remaining()
            precondition(budget > .zero)
            await sockets.add(inner)
            started.continuation.yield()
            try await Task.sleep(for: .seconds(30))
        }
    }
    var signals = started.stream.makeAsyncIterator()
    let ready = await signals.next()
    precondition(ready != nil, "nested inspection never reached its callback")
    nested.cancel()
    do {
        _ = try await nested.value
        fatalError("cancelling the live inspection must close it")
    } catch is CancellationError {
    }
    if let retired = await sockets.last {
        try await requireInactive(retired)
    }

    do {
        _ = try await socket.read(upTo: 0)
        fatalError("a zero-length read must be refused")
    } catch BigipError.invalid {
    }
    do {
        _ = try await socket.write(Data())
        fatalError("a zero-length write must be refused")
    } catch BigipError.invalid {
    }

    let request = Data("HEAD /inspect HTTP/1.1\r\nHost: localhost\r\n\r\n".utf8)
    var written = 0
    while written < request.count {
        let count = try await socket.write(request.dropFirst(written))
        precondition(count > 0)
        written += count
    }
    try await socket.flush()
    var response = Data()
    let headerEnd = Data("\r\n\r\n".utf8)
    while response.range(of: headerEnd) == nil {
        let part = try await socket.read(upTo: 4096 - response.count)
        precondition(!part.isEmpty)
        response.append(part)
    }
    precondition(String(decoding: response, as: UTF8.self).hasPrefix("HTTP/1.1 204 "))

    guard let local = BigipTransport.IPAddress(socket.local.ip),
          let peer = BigipAdaptor.IPAddress(socket.peer.ip) else {
        throw Refusal.unexpected
    }
    let query = TCPEvidence.Tuple(
        client: Endpoint(.ip(local), port: socket.local.port, routeDomain: 0),
        listener: Endpoint(.ip(peer), port: socket.peer.port, routeDomain: 0))
    let budget = try await socket.remaining()
    let sample = try await driver.tcpConnection(query, expected: identity, providers: providers, timeout: budget)
    precondition(sample.query == query && sample.device == identity)
    guard case .unique(let connection) = sample.match else { fatalError("expected a unique connection") }
    precondition(connection.origin == Endpoint("198.51.100.20:8443"))
    return sample
}

for socket in await sockets.handles {
    try await requireInactive(socket)
}
let initial = await sockets.handles.first!
precondition(initial.handshake == inspection.handshake)

let badTrust: [(String, Data, TLSHandshake.SNI)] = [
    ("wrong.example", ca, .send), ("localhost", other, .omit),
]
for (name, roots, mode) in badTrust {
    do {
        _ = try await TLSHandshake.inspect(endpoint, verificationName: name, sni: mode, caPEM: roots, timeout: .seconds(3)) {
            _ -> Void in throw Refusal.unexpected
        }
        fatalError("trust refusal must skip the inspector")
    } catch BigipError.integrity(let detail) {
        precondition(detail.code == "bigip.transport.certificate")
    }
}

do {
    _ = try await TLSHandshake.inspect(endpoint, verificationName: "localhost", sni: .omit, caPEM: ca, timeout: .seconds(3)) {
        socket -> Void in
        await sockets.add(socket)
        throw Refusal.application
    }
    fatalError("an inspector's refusal must be preserved")
} catch Refusal.application {
}
if let retired = await sockets.last {
    try await requireInactive(retired)
}

do {
    _ = try await TLSHandshake.inspect(endpoint, verificationName: "localhost", sni: .send, caPEM: ca,
                                       timeout: .milliseconds(500)) { socket in
        await sockets.add(socket)
        try await Task.sleep(for: .seconds(30))
    }
    fatalError("an inspector that is still suspended must not keep the socket open past its deadline")
} catch BigipError.deadline(let detail) {
    precondition(detail.code == "bigip.tls.inspection-deadline")
}
if let retired = await sockets.last {
    try await requireInactive(retired)
}

let cancelled = Task {
    withUnsafeCurrentTask { $0?.cancel() }
    return try await TLSHandshake.inspect(endpoint, verificationName: "localhost", sni: .send, caPEM: ca,
                                          timeout: .seconds(2)) { _ -> Void in throw Refusal.unexpected }
}
do {
    _ = try await cancelled.value
    fatalError("a cancelled inspection must fail before connecting")
} catch is CancellationError {
}
print("TLS inspection verified")
