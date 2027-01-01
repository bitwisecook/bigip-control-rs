// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip

/// The copy that traffic uses in the place of an original.
public struct PresentCopy: Hashable, Sendable {
    /// The copy.
    public let key: Key
    /// The digest of its state, which changes with each change of the copy.
    public let version: String
}

extension Device {
    /// Reads the copy that traffic uses in the place of a WAF policy or an access profile, after a change
    /// through a copy. Nil means that traffic uses the object itself, or neither.
    public func presentCopy(of original: Key) async throws -> PresentCopy? {
        let device = self
        return try await offThePool { call in
            try device.withKey(original) { (key) throws(BigipError) in
                var copy: OpaquePointer?
                var version: UnsafeMutablePointer<CChar>?
                try attempt { bigip_device_present_copy(device.handle.pointer, key, call, &copy, &version, $0) }
                defer {
                    bigip_key_free(copy)
                    bigip_text_free(version)
                }
                guard let copy, let version else { return nil }
                return PresentCopy(key: Key(borrowing: copy), version: String(cString: version))
            }
        }
    }
}
