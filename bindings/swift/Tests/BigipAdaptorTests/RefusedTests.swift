// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Run by bindings/tests/test_refused_registration.py, with the library of refusing_library.py.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipSecret
import BigipTransport
import Foundation
import Testing

private final class Silent: Exchange, SecretResolver {
    func send(_ request: Request) async throws -> Response { Response(status: 500, headers: [], body: []) }
    func resolve(_ lookup: SecretLookup) async throws -> String? { nil }
}

/// Weak references to the exchange, the resolver and an object of the credentials function.
private struct Held {
    weak var exchange: Silent?
    weak var resolver: Silent?
    weak var credentials: Silent?
}

private func openRefused() async -> Held {
    let (exchange, resolver, credentials) = (Silent(), Silent(), Silent())
    let held = Held(exchange: exchange, resolver: resolver, credentials: credentials)
    await #expect(throws: BigipError.self) {
        let providers = Providers.inMemory.secrets(resolver).credentials { _, _ in
            withExtendedLifetime(credentials) { nil }
        }
        _ = try await Adaptor.open(["east-a": try RestDriver(try .exchange(exchange))], providers: providers)
    }
    return held
}

@Test(.enabled(if: ProcessInfo.processInfo.environment["BIGIP_TEST_REFUSE"] != nil))
func aRefusedRegistrationReleasesTheCallback() async {
    let held = await openRefused()
    #expect(held.exchange == nil)
    #expect(held.resolver == nil)
    #expect(held.credentials == nil)
    if held.exchange == nil, held.resolver == nil, held.credentials == nil { print("\nreleased") }
}
