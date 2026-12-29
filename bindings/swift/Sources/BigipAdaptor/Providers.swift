// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip

/// Gives the password of an account on an authority at each login, or nil if you do not have
/// it. A thrown error or nil fails the login with `bigip.credentials.failed`.
public typealias CredentialFunction =
    @Sendable (_ authority: String, _ account: String) async throws -> String?

/// The providers of an adaptor: the journal, the resolver of secrets and the credentials.
public struct Providers: Sendable {
    var directory: String?
    var resolver: (any SecretResolver)?
    var password: CredentialFunction?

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

    /// The same providers with the function that gives the password of an account at each
    /// login. When the adaptor opens, each connection without one gets it, so a rotation needs no
    /// new connection. It runs as `Exchange.send` does.
    public func credentials(_ password: @escaping CredentialFunction) -> Providers {
        var copy = self
        copy.password = password
        return copy
    }
}

// The trampoline of the credentials: the context is a retained box, and the library releases it.

private final class CredentialBox: Sendable {
    let password: CredentialFunction
    init(_ password: @escaping CredentialFunction) { self.password = password }
}

private func credentialTrampoline(
    _ context: UnsafeMutableRawPointer?, _ authority: UnsafePointer<CChar>?, _ account: UnsafePointer<CChar>?,
    _ answer: OpaquePointer?
) -> Bool {
    guard let context, let authority, let account, let answer else { return false }
    let box = Unmanaged<CredentialBox>.fromOpaque(context).takeUnretainedValue()
    let names = (String(cString: authority), String(cString: account))
    let password = box.password
    guard case .success(let value?) = callback({ try await password(names.0, names.1) }) else { return false }
    var bytes = Array(value.utf8)
    defer { for index in bytes.indices { bytes[index] = 0 } }
    return bytes.withUnsafeBytes { bigip_secret_answer_set(answer, $0.baseAddress, $0.count) }
}

/// The C providers of the Swift providers.
package func cProviders(_ providers: Providers) throws(BigipError) -> Handle {
    let handle: Handle
    if let directory = providers.directory {
        handle = Handle(try make { bigip_providers_journal(directory, $0, $1) }, free: bigip_providers_free)
    } else {
        handle = Handle(bigip_providers_in_memory(), free: bigip_providers_free)
    }
    if let resolver = providers.resolver {
        let c = try cResolver(resolver)
        defer { bigip_secret_resolver_free(c) }
        guard bigip_providers_set_secrets(handle.pointer, c) else {
            throw BigipError.argument("the providers refused the resolver")
        }
    }
    if let password = providers.password {
        let context = Unmanaged.passRetained(CredentialBox(password) as AnyObject).toOpaque()
        guard bigip_providers_set_credentials(handle.pointer, credentialTrampoline, context, release) else {
            Unmanaged<AnyObject>.fromOpaque(context).release()
            throw BigipError.argument("the providers refused the credentials function")
        }
    }
    return handle
}
