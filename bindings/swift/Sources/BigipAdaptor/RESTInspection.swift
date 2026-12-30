// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipDriver
import BigipErrors
import BigipTransport
import CBigip
import Foundation

/// A read-only method for inspecting an iControl REST route.
public enum RESTMethod: Sendable {
    case get, head, options

    fileprivate var native: bigip_rest_method {
        switch self {
        case .get: bigip_rest_method(BIGIP_REST_GET)
        case .head: bigip_rest_method(BIGIP_REST_HEAD)
        case .options: bigip_rest_method(BIGIP_REST_OPTIONS)
        }
    }
}

/// The owned response to a read-only iControl REST request.
public struct RESTInspectionResponse: Sendable {
    /// One header in the order received, with its original value bytes.
    public struct Header: Sendable, Hashable {
        public let name: String
        public let valueBytes: Data

        /// The header value decoded as UTF-8. Use `valueBytes` for other encodings.
        public var value: String { String(decoding: valueBytes, as: UTF8.self) }
    }

    public let status: UInt16
    public let headers: [Header]
    public let body: Data

    fileprivate init(borrowing reply: OpaquePointer) throws(BigipError) {
        status = bigip_rest_response_status(reply)
        body = Self.copy(bigip_rest_response_body(reply))
        var fields: [Header] = []
        let count = bigip_rest_response_header_count(reply)
        fields.reserveCapacity(count)
        for index in 0..<count {
            var field = bigip_rest_header()
            guard bigip_rest_response_header(reply, index, &field) else {
                throw .internal(ErrorDetail(
                    code: "bigip.swift.no-handle", errorClass: "internal",
                    message: "the REST response omitted a header"))
            }
            fields.append(Header(
                name: String(decoding: Self.copy(field.name), as: UTF8.self),
                valueBytes: Self.copy(field.value)))
        }
        headers = fields
    }

    private static func copy(_ value: bigip_bytes) -> Data {
        guard let data = value.data, value.length > 0 else { return Data() }
        return Data(bytes: data, count: value.length)
    }
}

extension RestDriver {
    /// Inspects an iControl REST catalogue route.
    ///
    /// Supply unencoded path parameters in template order. Query items retain their order
    /// and duplicate names. A query item with a nil value sends an empty value.
    /// HTTP error statuses are responses. Transport and request errors throw.
    /// Cancelling the task stops the native wait.
    public func inspect(
        _ method: RESTMethod, route: String,
        parameters: [String] = [], query: [URLQueryItem] = [],
        providers: Providers = .inMemory
    ) async throws -> RESTInspectionResponse {
        let values = [route] + parameters + query.flatMap { [$0.name, $0.value ?? ""] }
        guard values.allSatisfy({ !$0.utf8.contains(0) }) else {
            throw BigipError.argument("a REST route or parameter contains a NUL byte")
        }
        var credentials = providers
        credentials.directory = nil
        let provided = try cProviders(credentials)
        let driver = handle
        return try await offThePool { call in
            let arena = Arena()
            defer { withExtendedLifetime((arena, driver, provided)) {} }
            let items = query.map {
                bigip_rest_query(name: arena.cString($0.name), value: arena.cString($0.value ?? ""))
            }
            var request = bigip_rest_request(
                route: arena.cString(route), parameters: arena.strings(parameters), parameter_count: parameters.count,
                query: arena.buffer(items), query_count: items.count, method: method.native)
            let reply = try make {
                bigip_driver_inspect_rest(driver.pointer, provided.pointer, &request, call, $0, $1)
            }
            defer { bigip_rest_response_free(reply) }
            return try RESTInspectionResponse(borrowing: reply)
        }
    }
}
