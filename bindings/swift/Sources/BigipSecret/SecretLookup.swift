// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip

/// What a resolver needs to get one secret.
public struct SecretLookup: Sendable, Hashable {
    /// Name of the source in the token or in the map, or empty text.
    public let source: String
    /// Kind of the source in the map, such as `vault`.
    public let kind: String
    /// Where the secret is, such as its path in a store or its name.
    public let location: String
    /// Version to get. Nil lets the store select it.
    public let version: String?
    /// Application that uses the secret.
    public let application: String
    /// Other fields of the source, in lexical order.
    public let settings: [Header]

    init(_ lookup: bigip_secret_lookup) {
        source = text(lookup.source) ?? ""
        kind = text(lookup.kind) ?? ""
        location = text(lookup.location) ?? ""
        version = text(lookup.version)
        application = text(lookup.application) ?? ""
        settings = UnsafeBufferPointer(start: lookup.settings, count: lookup.setting_count).map {
            Header(text($0.name) ?? "", text($0.value) ?? "")
        }
    }
}
