// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

/// The value of a database variable, `Sys.Db`, in the type that the range of the device gives.
public enum VariableValue: Sendable, Hashable {
    /// One of two opposite words, such as `enable` and `disable`.
    case flag(Bool)
    case number(Int)
    /// A number above `Int.max`.
    case largeNumber(UInt64)
    case address(Address)
    /// A word of the range, ports or another text.
    case text(String)
    /// A text that the variable has and that its range does not permit.
    case outsideRange(String)

    init?(_ value: bigip_variable_value) {
        let shown = BigipErrors.text(value.text) ?? ""
        switch Int(value.type) {
        case Int(BIGIP_VARIABLE_UNSET): return nil
        case Int(BIGIP_VARIABLE_FLAG): self = .flag(value.flag)
        case Int(BIGIP_VARIABLE_NUMBER): self = .number(Int(value.number))
        case Int(BIGIP_VARIABLE_LARGE_NUMBER): self = .largeNumber(value.large_number)
        case Int(BIGIP_VARIABLE_ADDRESS): self = Address(shown).map { .address($0) } ?? .text(shown)
        case Int(BIGIP_VARIABLE_OUTSIDE): self = .outsideRange(shown)
        default: self = .text(shown)
        }
    }
}

/// The values that the device permits for a database variable.
public struct VariableRange: Sendable, Hashable, CustomStringConvertible {
    public enum Limits: Sendable, Hashable {
        /// One of some words, in the order of the device.
        case words([String])
        /// A whole number. Nil is no limit.
        case integer(min: Int128?, max: Int128?)
        /// A text, with the smallest and the largest number of characters. Nil is no limit.
        case text(min: Int128?, max: Int128?)
        case address
        case ports
        /// A range that the library does not know: read `description`.
        case other
    }

    public let limits: Limits
    /// The range as text, for a person.
    public let description: String

    init(_ range: bigip_variable_range) {
        let (min, max) = (Self.limit(range.min), Self.limit(range.max))
        limits =
            switch Int(range.type) {
            case Int(BIGIP_RANGE_WORDS):
                .words((0..<range.word_count).compactMap { BigipErrors.text(range.words[$0]) })
            case Int(BIGIP_RANGE_INTEGER): .integer(min: min, max: max)
            case Int(BIGIP_RANGE_TEXT): .text(min: min, max: max)
            case Int(BIGIP_RANGE_ADDRESS): .address
            case Int(BIGIP_RANGE_PORTS): .ports
            default: .other
            }
        description = BigipErrors.text(range.text) ?? ""
    }

    private static func limit(_ value: bigip_variable_value) -> Int128? {
        switch Int(value.type) {
        case Int(BIGIP_VARIABLE_NUMBER): Int128(value.number)
        case Int(BIGIP_VARIABLE_LARGE_NUMBER): Int128(value.large_number)
        default: nil
        }
    }
}
