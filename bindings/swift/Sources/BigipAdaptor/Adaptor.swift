// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip

/// An open adaptor. Close it by dropping the last reference.
public final class Adaptor: Sendable {
    let handle: Handle

    private init(handle: Handle) {
        self.handle = handle
    }

    /// Opens an adaptor for the profiles, keyed by authority.
    public static func open(profiles: [String: Profile], providers: Providers = .inMemory)
        async throws -> Adaptor
    {
        try await offThePool { call in
            let profileHandle = Handle(bigip_profiles_new(), free: bigip_profiles_free)
            for authority in profiles.keys.sorted() {
                let profile = profiles[authority]!
                if case .archive(let name, let content) = profile.source {
                    try content.withUnsafeBufferPointer { buffer throws(BigipError) in
                        let bytes = bigip_bytes(data: buffer.baseAddress, length: buffer.count)
                        try attempt { bigip_profiles_add_archive(profileHandle.pointer, authority, name, bytes, $0) }
                    }
                } else {
                    let c = try cProfile(profile, authority: authority)
                    try withExtendedLifetime(c) { () throws(BigipError) in
                        try attempt { bigip_profiles_add(profileHandle.pointer, authority, c.pointer, $0) }
                    }
                }
            }
            let providerHandle: Handle
            if let directory = providers.directory {
                providerHandle = Handle(
                    try make { bigip_providers_journal(directory, $0, $1) }, free: bigip_providers_free)
            } else {
                providerHandle = Handle(bigip_providers_in_memory(), free: bigip_providers_free)
            }
            if let resolver = providers.resolver {
                let c = try cResolver(resolver)
                defer { bigip_secret_resolver_free(c) }
                guard bigip_providers_set_secrets(providerHandle.pointer, c) else {
                    throw BigipError.argument("the providers refused the resolver")
                }
            }
            let adaptor = try make { bigip_adaptor_open(profileHandle.pointer, providerHandle.pointer, call, $0, $1) }
            return Adaptor(handle: Handle(adaptor, free: bigip_adaptor_free))
        }
    }

    /// The device of an authority. No I/O.
    public func device(_ authority: String) throws(BigipError) -> Device {
        let device = try make { bigip_adaptor_device(handle.pointer, authority, $0, $1) }
        return Device(handle: Handle(device, free: bigip_device_free))
    }

    /// Finds a run by its ID, from this or another process.
    public func run(_ id: String) async throws -> Run {
        let handle = self.handle
        return try await offThePool { call in
            Run(handle: Handle(try make { bigip_adaptor_run(handle.pointer, id, call, $0, $1) }, free: bigip_run_free))
        }
    }

    /// Continues each run of the journal that has no final outcome.
    public func recover() async throws -> [RunStatus] {
        let handle = self.handle
        return try await offThePool { call in
            let statuses = try make { bigip_adaptor_recover(handle.pointer, call, $0, $1) }
            defer { bigip_run_statuses_free(statuses) }
            return (0..<bigip_run_statuses_count(statuses)).compactMap { index in
                bigip_run_statuses_at(statuses, index).map { RunStatus(borrowing: $0) }
            }
        }
    }
}

/// The C value of a profile that is not an archive. An ordered profile holds only REST and
/// tmsh profiles.
private func cProfile(_ profile: Profile, authority: String) throws(BigipError) -> Handle {
    switch profile.source {
    case .fixture(let device):
        return Handle(try make { bigip_profile_fixture(device.handle, $0, $1) }, free: bigip_profile_free)
    case .tmsh(let device):
        return Handle(try make { bigip_profile_fixture_tmsh(device.handle, $0, $1) }, free: bigip_profile_free)
    case .rest(let driver):
        let c = try cDriver(driver)
        defer { bigip_rest_driver_free(c) }
        return Handle(try make { bigip_profile_driver(c, $0, $1) }, free: bigip_profile_free)
    case .ordered(let parts):
        let handles = try parts.map { (part) throws(BigipError) -> Handle in
            switch part.source {
            case .archive, .ordered:
                throw BigipError.invalid(ErrorDetail(
                    code: "bigip.profile.drivers", errorClass: "invalid",
                    message: "an ordered profile of \(authority) holds only REST and tmsh profiles"))
            default:
                return try cProfile(part, authority: authority)
            }
        }
        let pointers: [OpaquePointer?] = handles.map(\.pointer)
        let ordered = try withExtendedLifetime(handles) { () throws(BigipError) in
            try pointers.withUnsafeBufferPointer { buffer throws(BigipError) in
                try make { bigip_profile_ordered(buffer.baseAddress, buffer.count, $0, $1) }
            }
        }
        return Handle(ordered, free: bigip_profile_free)
    case .archive:
        throw BigipError.argument("an archive profile has no C profile value")
    }
}
