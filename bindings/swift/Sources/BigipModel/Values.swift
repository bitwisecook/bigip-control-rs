// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import CBigip
import BigipTransport

/// A word of a field. A device of a later version can give a word that this version does not know.
public protocol Word: Sendable, Hashable {
    init(_ text: String)
    /// The word of the BIG-IP.
    var text: String { get }
    /// False for a word that this version does not know. An edit refuses it.
    var isKnown: Bool { get }
}

extension TenantChange.Effect: Word {}
extension TemporaryFile.State: Word {}
extension TemporaryFile.Reason: Word {}

/// An integer, or a word in its place, such as `indefinite`. A literal of each type makes one.
public enum NumberOrWord: Sendable, Hashable, CustomStringConvertible, ExpressibleByIntegerLiteral,
    ExpressibleByStringLiteral
{
    case number(Int)
    case word(String)

    init(_ text: String) { self = Int(text).map(Self.number) ?? .word(text) }

    public init(integerLiteral value: Int) { self = .number(value) }
    public init(stringLiteral value: String) { self = .word(value) }

    public var description: String {
        switch self {
        case .number(let number): String(number)
        case .word(let word): word
        }
    }
}

/// An item of a list, or a text that is not such a value, such as `ALL` between networks.
public enum ValueOrText<Value: Sendable & Hashable & LosslessStringConvertible>: Sendable, Hashable,
    CustomStringConvertible, ExpressibleByStringLiteral
{
    case value(Value)
    case text(String)

    /// Reads the value, or keeps the text.
    public init(_ text: String) { self = Value(text).map(Self.value) ?? .text(text) }

    public init(stringLiteral text: String) { self.init(text) }

    public var description: String {
        switch self {
        case .value(let value): value.description
        case .text(let text): text
        }
    }
}

/// An IPv4 or IPv6 address, without DNS.
public typealias IPAddress = BigipTransport.IPAddress

/// An IP address with its route domain, such as `10.0.0.1%5`.
public struct Address: Sendable, Hashable, LosslessStringConvertible {
    public var ip: IPAddress
    /// Nil is the default route domain of the partition.
    public var routeDomain: UInt32?

    public init(_ ip: IPAddress, routeDomain: UInt32? = nil) {
        self.ip = ip
        self.routeDomain = routeDomain
    }

    /// Reads the syntax of the BIG-IP. `any` and `any6` are every address. Nil for another text.
    public init?(_ description: String) {
        var text = description
        if text.hasPrefix("any6") {
            text = "::" + text.dropFirst(4)
        } else if text.hasPrefix("any") {
            text = "0.0.0.0" + text.dropFirst(3)
        }
        guard let endpoint = Endpoint(text), endpoint.port == nil, endpoint.folder == nil,
            case .ip(let ip) = endpoint.host
        else { return nil }
        self.init(ip, routeDomain: endpoint.routeDomain)
    }

    public var description: String { "\(ip)" + (routeDomain.map { "%\($0)" } ?? "") }
}

/// Where a monitor sends its probes, such as `*:80` or `192.0.2.5:*`.
public struct ProbeTarget: Sendable, Hashable, LosslessStringConvertible {
    /// Nil is the address of the member or the node that uses the monitor.
    public var address: Address?
    /// Nil is the port of the member.
    public var port: UInt16?
    /// Whether the text has no port, such as `*` for a monitor of the type `icmp`.
    public let isBare: Bool

    public init(_ address: Address? = nil, port: UInt16? = nil) {
        self.address = address
        self.port = port
        isBare = false
    }

    /// A target of a monitor without ports.
    public init(host: Address?) {
        address = host
        port = nil
        isBare = true
    }

    /// Reads the syntax of the BIG-IP. Nil for another text.
    public init?(_ description: String) {
        let leaf = description.split(separator: "/", omittingEmptySubsequences: false).last ?? ""
        let six = leaf.hasPrefix("*.") || leaf.filter { $0 == ":" }.count > 1
        guard leaf != "*", let split = leaf.lastIndex(of: six ? "." : ":") else {
            let address = Address(String(leaf))
            guard leaf == "*" || address != nil else { return nil }
            self.init(host: address)
            return
        }
        let host = leaf[..<split]
        let text = leaf[leaf.index(after: split)...]
        let address = Address(String(host))
        let port = UInt16(text)
        guard host == "*" || address != nil, text == "*" || port != nil else { return nil }
        self.init(address, port: port)
    }

    public var description: String {
        let host = address.map { "\($0)" } ?? "*"
        if isBare { return host }
        return host + (address?.ip.isIPv6 == true ? "." : ":") + (port.map { "\($0)" } ?? "*")
    }
}

/// An address and the length of its prefix, such as `10.0.0.0%5/8`. It keeps the bits of a host.
public struct IPNetwork: Sendable, Hashable, LosslessStringConvertible {
    public let address: Address
    /// The number of fixed bits.
    public let prefix: Int
    /// Whether the text has no length, such as `10.0.0.1` or `any`. BIG-IP keeps `10.0.0.1` and
    /// `10.0.0.1/32` as two entries of a list, so they are not equal.
    public let isBare: Bool

    /// Nil if the address does not have so many bits.
    public init?(_ address: Address, prefix: Int, isBare: Bool = false) {
        guard (0...address.ip.bytes.count * 8).contains(prefix) else { return nil }
        self.address = address
        self.prefix = prefix
        self.isBare = isBare
    }

    /// Reads the syntax of the BIG-IP. A text without a length is one address, and `any` is every
    /// address. Nil for another text.
    public init?(_ description: String) {
        let halves = description.split(separator: "/", maxSplits: 1, omittingEmptySubsequences: false)
        guard let address = Address(String(halves[0])) else { return nil }
        let whole = description.hasPrefix("any") ? 0 : address.ip.bytes.count * 8
        guard let prefix = halves.count == 1 ? whole : Int(halves[1]) else { return nil }
        self.init(address, prefix: prefix, isBare: halves.count == 1)
    }

    /// Whether an address is in the network. It does not compare the route domain.
    public func contains(_ ip: IPAddress) -> Bool {
        ip.bytes.count == address.ip.bytes.count
            && zip(ip.bytes, address.ip.bytes).enumerated().allSatisfy { index, pair in
                let fixed = min(max(prefix - index * 8, 0), 8)
                return (pair.0 ^ pair.1) & ~UInt8(truncatingIfNeeded: 0xff >> fixed) == 0
            }
    }

    public var description: String {
        if isBare, prefix == address.ip.bytes.count * 8 { return "\(address)" }
        if isBare, prefix == 0, address.ip.bytes.allSatisfy({ $0 == 0 }) {
            return (address.ip.isIPv6 ? "any6" : "any") + (address.routeDomain.map { "%\($0)" } ?? "")
        }
        return "\(address)/\(prefix)"
    }
}

/// An address or a DNS name, with an optional port and folder.
public typealias Endpoint = BigipTransport.Endpoint

/// The rule for the monitors of a pool, a member or a node.
public struct MonitorRule: Sendable, Hashable, CustomStringConvertible {
    private let text: String
    /// The monitors, for a rule that came from a view. Nil for a rule that the program made.
    public let monitors: Links<any BigipObject>?

    init(text: String, monitors: Links<any BigipObject>? = nil) {
        self.text = text
        self.monitors = monitors
    }

    /// The rule of the owner: the pool for a member, and the default for a node.
    public static let inherited = MonitorRule(text: "default")

    /// Each monitor must succeed.
    public static func all(_ monitor: any Target, _ more: any Target...) -> MonitorRule {
        MonitorRule(text: ([monitor] + more).map(\.ref.name).joined(separator: " and "))
    }

    /// At least this number of the monitors must succeed.
    public static func atLeast(_ minimum: Int, of monitors: [any Target]) -> MonitorRule {
        MonitorRule(text: "min \(minimum) of { \(monitors.map(\.ref.name).joined(separator: " ")) }")
    }

    /// The number of monitors that must succeed, or nil if each must.
    public var minimum: Int? {
        let words = text.split(separator: " ")
        return words.first == "min" && words.count > 2 && words[2] == "of" ? Int(words[1]) : nil
    }

    public var isInherited: Bool { text == "default" }

    public var description: String { text }

    public static func == (one: Self, other: Self) -> Bool { one.text == other.text }

    public func hash(into hasher: inout Hasher) { hasher.combine(text) }
}
