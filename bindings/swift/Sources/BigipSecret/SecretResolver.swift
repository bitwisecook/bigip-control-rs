// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip

/// Gets secrets from your store. A sync or an async `resolve` satisfies it. It runs as
/// `RestDriver.send` does.
public protocol SecretResolver: Sendable {
    /// The value, or nil if the store does not have the secret. A thrown error is no answer.
    func resolve(_ lookup: SecretLookup) async throws -> String?
}

/// A resolver from a function.
public struct SecretResolverFunction: SecretResolver {
    private let function: @Sendable (SecretLookup) async throws -> String?

    public init(_ resolve: @escaping @Sendable (SecretLookup) async throws -> String?) {
        function = resolve
    }

    public func resolve(_ lookup: SecretLookup) async throws -> String? {
        try await function(lookup)
    }
}

// The trampoline: the context is a retained box, and the library releases it.

private final class ResolverBox: Sendable {
    let resolver: any SecretResolver
    init(_ resolver: any SecretResolver) { self.resolver = resolver }
}

private func resolveTrampoline(
    _ context: UnsafeMutableRawPointer?, _ lookup: UnsafePointer<bigip_secret_lookup>?,
    _ answer: OpaquePointer?
) -> Bool {
    guard let context, let lookup, let answer else { return false }
    let box = Unmanaged<ResolverBox>.fromOpaque(context).takeUnretainedValue()
    let swiftLookup = SecretLookup(lookup.pointee)
    let resolver = box.resolver
    let result = callback { try await resolver.resolve(swiftLookup) }
    switch result {
    case .failure:
        return false
    case .success(nil):
        return true
    case .success(let value?):
        var bytes = Array(value.utf8)
        defer { for index in bytes.indices { bytes[index] = 0 } }
        return bytes.withUnsafeBytes { bigip_secret_answer_set(answer, $0.baseAddress, $0.count) }
    }
}

/// A C resolver for a Swift resolver. Free it with bigip_secret_resolver_free().
package func cResolver(_ resolver: any SecretResolver) throws(BigipError) -> OpaquePointer {
    let context = Unmanaged.passRetained(ResolverBox(resolver) as AnyObject).toOpaque()
    var message: UnsafeMutablePointer<CChar>?
    guard let handle = bigip_secret_resolver_new(resolveTrampoline, context, release, &message) else {
        Unmanaged<AnyObject>.fromOpaque(context).release()
        throw failure("bigip.swift.resolver", message)
    }
    return handle
}
