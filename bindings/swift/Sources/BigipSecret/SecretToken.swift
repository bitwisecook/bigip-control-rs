// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/// Says which secret a field uses, without its value.
public struct SecretToken: Sendable, Hashable {
    /// Name of the secret, or its location if there is a source.
    public var secret: String
    /// Name of the source with the location.
    public var source: String?
    /// Version of the secret. Nil lets the store select it.
    public var version: String?

    public init(_ secret: String, source: String? = nil, version: String? = nil) {
        self.secret = secret
        self.source = source
        self.version = version
    }
}
