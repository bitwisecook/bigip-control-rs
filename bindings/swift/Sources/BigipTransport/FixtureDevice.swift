// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

/// A device in memory, for tests.
public final class FixtureDevice: @unchecked Sendable {
    // The library makes the fixture safe to share between threads.
    package let handle: OpaquePointer

    private init(handle: OpaquePointer) {
        self.handle = handle
    }

    deinit {
        bigip_fixture_device_free(handle)
    }

    /// A device with one pool and its members, each with a ratio.
    public static func pool(_ name: String, members: [(name: String, ratio: Int64)]) throws(BigipError)
        -> FixtureDevice
    {
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        let list = members.map { bigip_fixture_member(name: arena.cString($0.name), ratio: $0.ratio) }
        let pointer = arena.buffer(list)
        let handle = try make { out, error in
            bigip_fixture_device_pool(name, pointer, list.count, out, error)
        }
        return FixtureDevice(handle: handle)
    }

    /// A copy that verifies its transport, so it carries secrets.
    public func verified() -> FixtureDevice {
        FixtureDevice(handle: bigip_fixture_device_verified(handle))
    }

    @discardableResult
    public func addMonitor(_ name: String, interval: Int64) -> Bool {
        bigip_fixture_device_add_monitor(handle, name, interval)
    }

    /// The ratio of a member of a pool, or nil.
    public func ratio(pool: String, member: String) -> Int64? {
        var value: Int64 = 0
        return bigip_fixture_device_ratio(handle, pool, member, &value) ? value : nil
    }

    /// Adds an access profile, applied, with a policy of two items: `<profile>_ent` with the
    /// caption `Start`, and `<profile>_end` with `Allow`. A change of an item is an apply cycle.
    @discardableResult
    public func addPortal(_ profile: String) -> Bool {
        bigip_fixture_device_add_portal(handle, profile)
    }

    /// Adds a virtual server that uses the profile, so traffic uses it.
    @discardableResult
    public func serve(_ virtualServer: String, profile: String) -> Bool {
        bigip_fixture_device_serve(handle, virtualServer, profile)
    }

    /// Number of profiles of a virtual server.
    public func virtualProfiles(_ virtualServer: String) -> Int {
        bigip_fixture_device_virtual_profiles(handle, virtualServer)
    }

    /// Number of lock and token data groups on the device.
    public var locks: Int { bigip_fixture_device_locks(handle) }

    /// True once a monitor has a password. The fixture never gives it back.
    public func hasPassword(monitor: String) -> Bool {
        bigip_fixture_device_has_password(handle, monitor)
    }

    public var commits: UInt32 { bigip_fixture_device_commits(handle) }

    /// Number of requests that were not a GET.
    public var writes: Int { bigip_fixture_device_writes(handle) }

    /// Sends one request to the fixture and gives its answer, so an exchange of a test can
    /// return it from `send`.
    public func answer(_ request: Request) throws(BigipError) -> Response {
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        let headers = request.headers.map {
            bigip_rest_header(name: arena.bytes(Array($0.name.utf8)), value: arena.bytes(Array($0.value.utf8)))
        }
        var message = bigip_rest_message(
            method: arena.cString(request.method), target: arena.cString(request.target),
            headers: arena.buffer(headers), header_count: headers.count, body: arena.bytes(request.body))
        var reply: OpaquePointer?
        try attempt { bigip_fixture_device_exchange(handle, &message, &reply, $0) }
        guard let reply else {
            throw BigipError.internal(ErrorDetail(
                code: "bigip.swift.no-handle", errorClass: "internal", message: "the fixture gave no reply"))
        }
        defer { bigip_rest_response_free(reply) }
        let replyHeaders = (0..<bigip_rest_response_header_count(reply)).compactMap { index -> Header? in
            var header = bigip_rest_header()
            guard bigip_rest_response_header(reply, index, &header) else { return nil }
            return Header(string(header.name), string(header.value))
        }
        return Response(
            status: bigip_rest_response_status(reply), headers: replyHeaders,
            body: bytes(bigip_rest_response_body(reply)))
    }
}
