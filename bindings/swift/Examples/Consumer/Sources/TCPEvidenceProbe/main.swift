// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Foundation

// Find one TCP connection in the connection table of a device, and examine the evidence. The test
// gives a local server in the place of the device.
precondition(ProcessInfo.processInfo.environment["PATH"] == "")
let arguments = CommandLine.arguments
precondition(arguments.count == 3)
// Use tmsh through the shell of iControl REST.
let https = try Connection.https(arguments[1], account: "reader", ca: .file(arguments[2]))
let driver = try TmshDriver(Connection.shellOverRest(https))
let providers = Providers.journal("/dev/null/unused-read-journal").credentials { _, account in
    precondition(account == "reader")
    return "fixture"
}
// Name the device that must answer, and the two ends of the connection. `%0` is the route domain.
let identity = TCPEvidence.Identity(member: "baseMac:02:00:00:00:00:01", version: "21.1.0.4", build: "0.0.3")
let query = TCPEvidence.Tuple(client: Endpoint("192.0.2.1%0:51000")!, listener: Endpoint("192.0.2.2%0:443")!)
// A scope tells where the connection must be: at a local virtual server, or at one that moves at a
// failover.
let owner = TCPEvidence.Owner(group: "/Common/floating", local: "/Common/local", members: ["/Common/local", "/Common/peer"])
let local = TCPEvidence.Scope.localListener(virtualServer: "/Common/listener", virtualAddress: "/Common/192.0.2.2")
let floating = TCPEvidence.Scope.floatingListener(
    virtualServer: "/Common/listener", virtualAddress: "/Common/192.0.2.2", owner: owner)

func read(_ scope: TCPEvidence.Scope = .exact) async throws -> TCPEvidence.Sample {
    try await driver.tcpConnection(query, expected: identity, scope: scope, providers: providers, timeout: .seconds(5))
}

// The result has three forms: absent, more than one, or one connection.
let absent = try await read()
precondition(absent.match == .absent)
let ambiguous = try await read(.owner(owner))
precondition(ambiguous.match == .ambiguous(count: 2))
let sample = try await read(local)
let selected = try await read(floating)
// A connection to the pool member can have a translated source address.
guard case .unique(let translated) = selected.match else {
    fatalError("expected a unique floating listener sample")
}
precondition(translated.translatedSource == Endpoint("198.51.100.10%0:62000"))

// The virtual server changed during the read, so the library gives no sample.
do {
    _ = try await read(local)
    fatalError("the changed listener must withhold the sample")
} catch BigipError.stale(let detail) {
    precondition(detail.code == "bigip.preview.incomplete-baseline")
}

// The next three requests are not exact, so the library refuses them before a read.
let duplicates = TCPEvidence.Owner(group: owner.group, local: owner.local, members: [owner.local, owner.local])
do {
    _ = try await read(.owner(duplicates))
    fatalError("duplicate owners must be refused")
} catch BigipError.invalid {
}

let implicit = TCPEvidence.Tuple(client: query.client, listener: Endpoint("192.0.2.2:443")!)
do {
    _ = try await driver.tcpConnection(implicit, expected: identity, providers: providers)
    fatalError("the query must require an explicit route domain")
} catch BigipError.invalid {
}

let suffixed = TCPEvidence.Identity(member: identity.member + "\0unexpected", version: identity.version, build: identity.build)
do {
    _ = try await driver.tcpConnection(query, expected: suffixed, providers: providers)
    fatalError("the identity cannot be truncated")
} catch BigipError.invalid {
}

// A cancelled task sends no request.
let cancelled = Task {
    withUnsafeCurrentTask { $0?.cancel() }
    return try await read()
}
do {
    _ = try await cancelled.value
    fatalError("the cancelled task must fail before reading")
} catch is CancellationError {
}

// The sample has the device, the question and the time of the read.
precondition(sample.device == identity && sample.query == query)
precondition(sample.observedAt.unixSeconds > 0 && sample.observedAt.nanoseconds < 1_000_000_000)
guard case .unique(let row) = sample.match else {
    fatalError("expected a unique local listener sample")
}
precondition(row.clientSide.client == Endpoint("192.0.2.1:51000"))
precondition(row.translatedSource == nil && row.origin == Endpoint("198.51.100.20:8443"))
print("TCP evidence verified")
