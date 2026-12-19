// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

/// A value of a field. A null is not a value: see `Field.State.null` and `Desired.null`.
public indirect enum Value: Sendable, Hashable {
    case text(String)
    case integer(Int64)
    case flag(Bool)
    case address(String)
    case endpoint(String)
    case list([Value])

    /// The text of a text, an address or an endpoint.
    public var text: String? {
        switch self {
        case .text(let s), .address(let s), .endpoint(let s): return s
        default: return nil
        }
    }

    public var integer: Int64? {
        if case .integer(let i) = self { return i }
        return nil
    }

    public var flag: Bool? {
        if case .flag(let b) = self { return b }
        return nil
    }

    public var list: [Value]? {
        if case .list(let items) = self { return items }
        return nil
    }

    /// Copies a value that the library lends. NONE is nil.
    init?(_ data: bigip_data) {
        switch Int(data.type) {
        case Int(BIGIP_DATA_TEXT): self = .text(BigipErrors.text(data.text) ?? "")
        case Int(BIGIP_DATA_INTEGER): self = .integer(data.integer)
        case Int(BIGIP_DATA_FLAG): self = .flag(data.flag)
        case Int(BIGIP_DATA_ADDRESS): self = .address(BigipErrors.text(data.text) ?? "")
        case Int(BIGIP_DATA_ENDPOINT): self = .endpoint(BigipErrors.text(data.text) ?? "")
        case Int(BIGIP_DATA_LIST):
            let buffer = UnsafeBufferPointer(start: data.items, count: data.count)
            self = .list(buffer.map { Value($0) ?? .text("") })
        default: return nil
        }
    }
}

extension Value: ExpressibleByStringLiteral, ExpressibleByIntegerLiteral,
    ExpressibleByBooleanLiteral, ExpressibleByArrayLiteral
{
    public init(stringLiteral value: String) { self = .text(value) }
    public init(integerLiteral value: Int64) { self = .integer(value) }
    public init(booleanLiteral value: Bool) { self = .flag(value) }
    public init(arrayLiteral elements: Value...) { self = .list(elements) }
}

/// The desired state of a field in an add or a converge.
public enum Desired: Sendable, Hashable {
    case value(Value)
    /// An explicit null. Only a converge accepts it.
    case null
    /// A value that another resource gives later. Qualify refuses until a later edit gives it.
    case pending(String)
}

extension Desired: ExpressibleByStringLiteral, ExpressibleByIntegerLiteral,
    ExpressibleByBooleanLiteral
{
    public init(stringLiteral value: String) { self = .value(.text(value)) }
    public init(integerLiteral value: Int64) { self = .value(.integer(value)) }
    public init(booleanLiteral value: Bool) { self = .value(.flag(value)) }
}
