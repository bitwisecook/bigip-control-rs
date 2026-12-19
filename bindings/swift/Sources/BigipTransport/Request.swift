// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

/// One HTTP header.
public struct Header: Sendable, Hashable {
    public var name: String
    public var value: String

    public init(_ name: String, _ value: String) {
        self.name = name
        self.value = value
    }
}

/// An iControl REST request that your exchange sends. The body can contain the value of a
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

    init(_ message: UnsafePointer<bigip_rest_message>) {
        let m = message.pointee
        method = text(m.method) ?? ""
        target = text(m.target) ?? ""
        headers = UnsafeBufferPointer(start: m.headers, count: m.header_count).map {
            Header(string($0.name), string($0.value))
        }
        body = bytes(m.body)
    }
}

/// The answer of the device to one request.
public struct Response: Sendable {
    /// HTTP status, from 100 to 999.
    public var status: UInt16
    public var headers: [Header]
    public var body: [UInt8]

    public init(status: UInt16, headers: [Header] = [], body: [UInt8] = []) {
        self.status = status
        self.headers = headers
        self.body = body
    }

    func write(to answer: OpaquePointer) -> Bool {
        guard bigip_rest_answer_set_status(answer, status) else { return false }
        for header in headers where !bigip_rest_answer_add_header(answer, header.name, header.value) {
            return false
        }
        return body.withUnsafeBytes { raw in
            raw.isEmpty || bigip_rest_answer_add_body(answer, raw.baseAddress, raw.count)
        }
    }
}

func bytes(_ value: bigip_bytes) -> [UInt8] {
    guard let data = value.data, value.length > 0 else { return [] }
    return Array(UnsafeBufferPointer(start: data, count: value.length))
}

func string(_ value: bigip_bytes) -> String {
    String(decoding: bytes(value), as: UTF8.self)
}
