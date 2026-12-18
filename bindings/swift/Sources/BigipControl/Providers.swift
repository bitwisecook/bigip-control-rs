// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import CBigip
import Synchronization

/// One HTTP header.
public struct Header: Sendable, Hashable {
    public var name: String
    public var value: String

    public init(_ name: String, _ value: String) {
        self.name = name
        self.value = value
    }
}

/// The request and the place for its answer, while the library waits in the callback.
final class Exchange: @unchecked Sendable {
    // The pointers are valid only while `open` is true: the thread of the library waits
    // in the callback until `close()`.
    private let message: UnsafePointer<bigip_rest_message>
    private let answer: OpaquePointer
    private let open = Mutex(true)

    init(message: UnsafePointer<bigip_rest_message>, answer: OpaquePointer) {
        self.message = message
        self.answer = answer
    }

    func close() {
        open.withLock { $0 = false }
    }

    /// Runs a function with the C request and answer, if the callback has not returned.
    func with(_ body: (UnsafePointer<bigip_rest_message>, OpaquePointer) -> Bool) -> Bool {
        open.withLock { open in open ? body(message, answer) : false }
    }
}

/// An iControl REST request that your driver sends. The body can contain the value of a
/// secret, so do not write it to a log.
public struct Request: Sendable {
    /// HTTP method, such as `GET`.
    public let method: String
    /// Path and query, without the host.
    public let target: String
    /// Headers. They have no credentials.
    public let headers: [Header]
    /// Body. It is empty for a read.
    public let body: [UInt8]
    let exchange: Exchange?

    init(_ message: UnsafePointer<bigip_rest_message>, exchange: Exchange) {
        let m = message.pointee
        method = text(m.method) ?? ""
        target = text(m.target) ?? ""
        headers = UnsafeBufferPointer(start: m.headers, count: m.header_count).map {
            Header(string($0.name), string($0.value))
        }
        body = bytes(m.body)
        self.exchange = exchange
    }
}

/// The answer of the device to one request.
public struct Response: Sendable {
    /// HTTP status, from 100 to 999.
    public var status: UInt16
    public var headers: [Header]
    public var body: [UInt8]
    // An answer that the fixture already wrote for this exchange.
    let forwarded: Exchange?

    public init(status: UInt16, headers: [Header] = [], body: [UInt8] = []) {
        self.status = status
        self.headers = headers
        self.body = body
        forwarded = nil
    }

    init(forwarded exchange: Exchange) {
        status = 0
        headers = []
        body = []
        forwarded = exchange
    }

    func write(to answer: OpaquePointer, for exchange: Exchange) -> Bool {
        if let forwarded { return forwarded === exchange }
        guard bigip_rest_answer_set_status(answer, status) else { return false }
        for header in headers where !bigip_rest_answer_add_header(answer, header.name, header.value) {
            return false
        }
        return body.withUnsafeBytes { raw in
            raw.isEmpty || bigip_rest_answer_add_body(answer, raw.baseAddress, raw.count)
        }
    }
}

/// An iControl REST driver that you write. A sync or an async `send` satisfies it.
///
/// The library calls `send` while a thread of a wait or of the library waits for it. The
/// function runs as a task on the global concurrent executor, never on an actor of the
/// program: hop to your actor in the function if you need one. A thrown error is no answer:
/// the library reports that the result is not known.
public protocol RestDriver: Sendable {
    /// True if `send` verifies the certificate of the appliance. The library sends a secret
    /// only through a driver that does.
    var verifiesTLS: Bool { get }
    /// Sends one request one time, and gives the answer of the device, with any status.
    func send(_ request: Request) async throws -> Response
}

extension RestDriver {
    public var verifiesTLS: Bool { false }
}

/// A driver from a function.
public struct RestDriverFunction: RestDriver {
    public let verifiesTLS: Bool
    private let function: @Sendable (Request) async throws -> Response

    public init(verifiesTLS: Bool = false, _ send: @escaping @Sendable (Request) async throws -> Response) {
        self.verifiesTLS = verifiesTLS
        function = send
    }

    public func send(_ request: Request) async throws -> Response {
        try await function(request)
    }
}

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

/// A device in memory, for tests.
public final class FixtureDevice: @unchecked Sendable {
    // The library makes the fixture safe to share between threads.
    let handle: OpaquePointer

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

    /// True once a monitor has a password. The fixture never gives it back.
    public func hasPassword(monitor: String) -> Bool {
        bigip_fixture_device_has_password(handle, monitor)
    }

    public var commits: UInt32 { bigip_fixture_device_commits(handle) }

    /// Number of requests that were not a GET.
    public var writes: Int { bigip_fixture_device_writes(handle) }

    /// Answers a request that your driver got. Return the response from `send` for the same
    /// request: the fixture writes the answer directly. Nil after `send` returned.
    public func answer(_ request: Request) -> Response? {
        guard let exchange = request.exchange else { return nil }
        let answered = exchange.with { message, answer in
            bigip_fixture_device_answer(handle, message, answer)
        }
        return answered ? Response(forwarded: exchange) : nil
    }
}

/// How the adaptor reaches the device of an authority.
public struct Profile: Sendable {
    enum Source: Sendable {
        case fixture(FixtureDevice)
        case rest(any RestDriver)
        case archive(name: String, content: [UInt8])
    }

    let source: Source

    /// The fixture device, for tests.
    public static func fixture(_ device: FixtureDevice) -> Profile {
        Profile(source: .fixture(device))
    }

    /// iControl REST through your driver.
    public static func rest(_ driver: some RestDriver) -> Profile {
        Profile(source: .rest(driver))
    }

    /// iControl REST through a function.
    public static func rest(
        verifiesTLS: Bool = false, _ send: @escaping @Sendable (Request) async throws -> Response
    ) -> Profile {
        Profile(source: .rest(RestDriverFunction(verifiesTLS: verifiesTLS, send)))
    }

    /// An archive (UCS or SCF) from bytes. It is read-only.
    public static func archive(name: String, content: [UInt8]) -> Profile {
        Profile(source: .archive(name: name, content: content))
    }
}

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

// The trampolines: the context is a retained box, and the library releases it.

private final class DriverBox: Sendable {
    let driver: any RestDriver
    init(_ driver: any RestDriver) { self.driver = driver }
}

private final class ResolverBox: Sendable {
    let resolver: any SecretResolver
    init(_ resolver: any SecretResolver) { self.resolver = resolver }
}

private func release(_ context: UnsafeMutableRawPointer?) {
    guard let context else { return }
    Unmanaged<AnyObject>.fromOpaque(context).release()
}

private func sendTrampoline(
    _ context: UnsafeMutableRawPointer?, _ request: UnsafePointer<bigip_rest_message>?,
    _ answer: OpaquePointer?
) -> Bool {
    guard let context, let request, let answer else { return false }
    let box = Unmanaged<DriverBox>.fromOpaque(context).takeUnretainedValue()
    let exchange = Exchange(message: request, answer: answer)
    let swiftRequest = Request(request, exchange: exchange)
    let driver = box.driver
    let result = callback { try await driver.send(swiftRequest) }
    defer { exchange.close() }
    guard case .success(let response) = result else { return false }
    return response.write(to: answer, for: exchange)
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

/// A C driver for a Swift driver. Free it with bigip_rest_driver_free().
func cDriver(_ driver: any RestDriver) throws(BigipError) -> OpaquePointer {
    let context = Unmanaged.passRetained(DriverBox(driver) as AnyObject).toOpaque()
    var message: UnsafeMutablePointer<CChar>?
    guard let handle = bigip_rest_driver_new(sendTrampoline, context, release, &message) else {
        Unmanaged<AnyObject>.fromOpaque(context).release()
        throw failure("bigip.swift.driver", message)
    }
    bigip_rest_driver_set_verifies_tls(handle, driver.verifiesTLS)
    return handle
}

/// A C resolver for a Swift resolver. Free it with bigip_secret_resolver_free().
func cResolver(_ resolver: any SecretResolver) throws(BigipError) -> OpaquePointer {
    let context = Unmanaged.passRetained(ResolverBox(resolver) as AnyObject).toOpaque()
    var message: UnsafeMutablePointer<CChar>?
    guard let handle = bigip_secret_resolver_new(resolveTrampoline, context, release, &message) else {
        Unmanaged<AnyObject>.fromOpaque(context).release()
        throw failure("bigip.swift.resolver", message)
    }
    return handle
}

private func failure(_ code: String, _ message: UnsafeMutablePointer<CChar>?) -> BigipError {
    let text = message.map { String(cString: $0) } ?? "the library refused the function"
    bigip_parse_error_free(message)
    return .internal(ErrorDetail(code: code, errorClass: "internal", message: text))
}

private func bytes(_ value: bigip_bytes) -> [UInt8] {
    guard let data = value.data, value.length > 0 else { return [] }
    return Array(UnsafeBufferPointer(start: data, count: value.length))
}

private func string(_ value: bigip_bytes) -> String {
    String(decoding: bytes(value), as: UTF8.self)
}
