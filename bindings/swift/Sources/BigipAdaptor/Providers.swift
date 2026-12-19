// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipSecret

/// The providers of an adaptor: the journal and the resolver of secrets.
public struct Providers: Sendable {
    var directory: String?
    var resolver: (any SecretResolver)?

    /// A journal in memory, which ends with the process.
    public static var inMemory: Providers { Providers() }

    /// A durable journal in a directory.
    public static func journal(_ directory: String) -> Providers {
        Providers(directory: directory)
    }

    /// The same providers with a resolver. The driver calls it just before the send.
    public func secrets(_ resolver: some SecretResolver) -> Providers {
        var copy = self
        copy.resolver = resolver
        return copy
    }

    /// The same providers with a resolver function.
    public func secrets(_ resolve: @escaping @Sendable (SecretLookup) async throws -> String?) -> Providers {
        secrets(SecretResolverFunction(resolve))
    }
}
