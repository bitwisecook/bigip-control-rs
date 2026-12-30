// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import CryptoKit
import Foundation

func digest(_ text: String) -> Data {
    let chars = Array(text)
    precondition(chars.count == 64)
    return Data(stride(from: 0, to: chars.count, by: 2).map {
        UInt8(String(chars[$0...($0 + 1)]), radix: 16)!
    })
}

let args = CommandLine.arguments
precondition(args.count == 7 && ProcessInfo.processInfo.environment["PATH"] == "")
let https = try Connection.https(args[5], account: "reader", ca: .file(args[6]))
let driver = try TmshDriver(Connection.shellOverRest(https))
let insecure = try Connection.https(args[5], account: "reader", verifyTLS: false)
let unprotected = try TmshDriver(Connection.shellOverRest(insecure))
let providers = Providers.journal("/dev/null/unused-read-journal").credentials { _, account in
    precondition(account == "reader")
    return "fixture"
}
let identity = TCPEvidence.Identity(member: "baseMac:02:00:00:00:00:01", version: "21.1.0.4", build: "0.0.3")
let local = TCPEvidence.Scope.localListener(virtualServer: "/Common/listener", virtualAddress: "/Common/addr")
let owner = TCPEvidence.Owner(group: "/Common/floating", local: "/Common/local", members: ["/Common/local", "/Common/peer"])
let floating = TCPEvidence.Scope.floatingListener(virtualServer: "/Common/listener", virtualAddress: "/Common/addr", owner: owner)
let roots = digest(args[3])
let leaf = digest(args[4])

func observe(_ target: TmshDriver, scope: TCPEvidence.Scope, sni: TLSHandshake.SNI = .send,
             pin: Data = leaf) async throws -> TCPEvidence.TLSListenerObservation {
    try await target.observeTLSListener(
        .init(endpoint: args[1], verificationName: "localhost", sni: sni, caPEM: Data(args[2].utf8),
              routeDomain: 7, timeout: .seconds(3), leafSHA256: pin),
        expected: identity, scope: scope, providers: providers)
}

let named = try await observe(driver, scope: local)
let unnamed = try await observe(driver, scope: floating, sni: .omit)

func refuses(_ target: TmshDriver, pin: Data = leaf, code: String) async throws {
    do {
        _ = try await observe(target, scope: local, pin: pin)
        fatalError("an invalid observation succeeded")
    } catch BigipError.integrity(let detail) {
        precondition(detail.code == code)
    }
}
try await refuses(driver, code: "bigip.connection.evidence")
try await refuses(driver, pin: Data(count: 32), code: "bigip.tls.probe-evidence")
try await refuses(unprotected, code: "bigip.connection.carrier")
let cancelled = Task {
    withUnsafeCurrentTask { $0?.cancel() }
    return try await observe(driver, scope: local)
}
do {
    _ = try await cancelled.value
    fatalError("an already cancelled observation was admitted")
} catch is CancellationError {
}

precondition(named.handshake.sni == .send && unnamed.handshake.sni == .omit)
for observed in [named, unnamed] {
    precondition(observed.handshake.endpoint == args[1] && observed.handshake.verifiedName == "localhost")
    precondition(observed.handshake.trustRootsSHA256 == roots && Data(SHA256.hash(data: observed.handshake.leafDER)) == leaf)
    precondition(observed.sample.device == identity)
    precondition(observed.sample.query.client == Endpoint("\(observed.local.ip)%7:\(observed.local.port)"))
    precondition(observed.sample.query.listener == Endpoint("\(observed.peer.ip)%7:\(observed.peer.port)"))
    guard case .unique(let row) = observed.sample.match else { fatalError("unique row required") }
    precondition(row.translatedSource == nil && row.origin == Endpoint("198.51.100.20:8443"))
}
print("TLS listener attribution verified")
