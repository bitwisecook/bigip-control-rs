// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The documents of the engines that extend BIG-IP. `bigip-control-generate swift-documents` writes one
// file for each engine, such as `As3.swift` with the namespace `As3`, which has a class for each block.
//
//     let declaration = try As3.parse(json)
//     for service in declaration.all(As3.ServiceHttps.self) {
//         if case .block(let pool) = try service.pool { print(pool.node, try pool.loadBalancingMode) }
//     }
//
// A property gives its default, or nil, when the document does not have it. It throws for a value of a
// wrong type, and for a link that leads to nothing. No call here does I/O or changes a document.

import BigipAdaptor
import BigipErrors
import BigipModel
import BigipTransport
import CBigip
import Foundation

/// An engine. Each namespace of this module, such as `As3`, is one.
public protocol DocumentEngine {
    /// The name of the engine, such as `as3`.
    static var engine: String { get }
    /// The class of an ID, such as `Monitor:http`, or nil if the types do not have it.
    static func block(_ id: String) -> Block.Type?
}

extension DocumentEngine {
    /// Reads one block that is not in a whole document, such as a reply of the engine.
    public static func parse<T: Block>(_ json: String, as type: T.Type) throws(BigipError) -> Document<T> {
        guard let own = block(type.classID), own == type else {
            throw .argument("\(type) is not a class of the documents of \(engine)")
        }
        // The library selects the variant from the words of the block.
        let id = type.classID.prefix { $0 != ":" }
        let source = try DocumentSource(engine: engine, type: String(id), json: json, block: block)
        guard case .block(let root)? = try source.root(), let root = root as? T else {
            throw .document("type", "the document is not a \(type)")
        }
        return Document(root: root, source: source)
    }

    static func read(_ json: String) throws(BigipError) -> DocumentSource {
        try DocumentSource(engine: engine, type: nil, json: json, block: block)
    }
}

/// A document, with its objects, its links and its check. It cannot change.
public struct Document<Root: Sendable>: Sendable, CustomDebugStringConvertible {
    /// The whole document.
    public let root: Root
    let source: DocumentSource

    /// The engine, such as `as3`.
    public var engine: String { source.engine }

    /// The version of the engine that the types are from.
    public var version: String { text(bigip_document_version(source.pointer)) ?? "" }

    /// What does not follow the types.
    public var findings: [Finding] {
        (0..<bigip_document_finding_count(source.pointer)).compactMap { index in
            bigip_document_finding_at(source.pointer, index).map { Finding($0.pointee) }
        }
    }

    /// Each block of one class, at any depth, in the order of the document.
    public func all<T: Block>(_ type: T.Type) -> [T] {
        (0..<bigip_document_block_count(source.pointer)).compactMap { index in
            bigip_document_block_at(source.pointer, index).flatMap { source.block($0) as? T }
        }
    }

    /// The block at a JSON pointer, such as `/web/app/pool`, or nil. An empty text is the whole document.
    public subscript(pointer: String) -> Block? {
        bigip_document_block(source.pointer, pointer).map(source.block)
    }

    /// The JSON of the document, with its secrets.
    public var json: String { source.json }

    /// It shows no value of the document.
    public var debugDescription: String {
        "\(engine) \(version): \(bigip_document_block_count(source.pointer)) blocks"
    }
}

/// What does not follow the types. It never has a value of the document.
public struct Finding: Sendable, Hashable, CustomStringConvertible {
    /// True for a wrong type. False if it can be correct for another version of the engine.
    public let isError: Bool
    /// The JSON pointer of the value. It has `*` in the place of a name that is a secret.
    public let path: String
    /// Such as `type`, `unknown_property`, `missing` or `limit`.
    public let rule: String
    /// The property, for the rules `missing` and `unknown_class`.
    public let property: String?
    /// The types that the value can have, for the rule `type`.
    public let expected: [String]
    /// The finding as a sentence.
    public let description: String

    init(_ finding: bigip_document_finding) {
        isError = finding.is_error
        path = text(finding.path) ?? ""
        rule = text(finding.rule) ?? ""
        property = text(finding.property)
        expected = texts(finding.expected, finding.expected_count)
        description = text(finding.text) ?? ""
    }
}

/// A block of a document. Two blocks are equal if they are the same place of the same document.
public class Block: @unchecked Sendable, Hashable, CustomDebugStringConvertible {
    /// The ID of the class in the types of the engine.
    public class var classID: String { "" }

    /// The place: the path, the JSON and the users of the block.
    public let node: Node

    package required init(_ node: Node) { self.node = node }

    public static func == (one: Block, other: Block) -> Bool {
        one.node.source === other.node.source && one.node.path == other.node.path
    }

    public func hash(into hasher: inout Hasher) { hasher.combine(node.path) }

    /// It shows no value of the document.
    public var debugDescription: String { "\(type(of: self))(\(node))" }
}

/// A block whose class the types do not have. Its node has the JSON.
public final class UnknownBlock: Block, @unchecked Sendable {}

/// The place of a block in its document. It is beside the block, which can have a property of any name.
public struct Node: @unchecked Sendable, CustomStringConvertible {
    /// A link that leads to a block.
    public struct User: Sendable {
        /// The nearest block that has the link.
        public let object: Block
        /// The JSON pointer of the link, such as `/web/app/service/pool`.
        public let path: String
    }

    let source: DocumentSource
    /// The document lends it, and the source keeps the document.
    let block: UnsafePointer<bigip_block>

    /// The JSON pointer of the block, such as `/web/app/pool`.
    public var path: String { text(block.pointee.path) ?? "" }

    /// The name that the document gives to the block, such as `pool`.
    public var name: String { text(block.pointee.name) ?? "" }

    /// The class of the engine, such as `Monitor:http`, or nil if the types do not have it.
    public var type: String? { text(block.pointee.class_id) }

    /// The block that has this one, or nil for the whole document.
    public var parent: Block? {
        block.pointee.parent.flatMap { bigip_document_block(source.pointer, $0) }.map(source.block)
    }

    /// Each link of the document that leads to the block.
    public var usedBy: [User] {
        UnsafeBufferPointer(start: block.pointee.users, count: block.pointee.user_count).compactMap { user in
            bigip_document_block(source.pointer, user.block).map {
                User(object: source.block($0), path: text(user.path) ?? "")
            }
        }
    }

    /// Whether the document gives a property, by its name in the document. If not, a read gives the
    /// default or nil.
    public func isGiven(_ property: String) -> Bool {
        texts(block.pointee.given, block.pointee.given_count).contains(property)
    }

    /// The names in the document that the class does not have.
    public var unknownProperties: [String] { texts(block.pointee.unknown, block.pointee.unknown_count) }

    /// The JSON of the block, with its secrets.
    public var json: String { source.json(at: path) }

    /// The path, with `*` in the place of a name that is a secret.
    public var description: String {
        let shown = text(block.pointee.shown) ?? path
        return shown.isEmpty ? "the document" : shown
    }
}

/// An object of a device that a document names with its path.
public struct DeviceLink: Sendable, Hashable, CustomStringConvertible {
    /// The full path, such as `/Common/http`, or the ID of an object that has no path.
    public let path: String
    /// The kinds that the object can have. `ltm/monitor/*` is each monitor. Empty if the types do not say.
    public let kinds: [String]
    /// The address in the REST service, if the document names the object with one.
    public let address: String?

    public init(_ path: String, kinds: [String] = [], address: String? = nil) {
        self.path = path
        self.kinds = kinds
        self.address = address
    }

    /// The object in a view of the device. It throws `notLoaded` if the load did not read a kind that the
    /// object can have, and `notFound` if the device does not have the object.
    public func find(in view: BigipAdaptor.View) throws(BigipError) -> any BigipObject {
        try view.object(view.named(path, kinds: kinds))
    }

    public var description: String { path }
}

/// A link of a document.
public enum Reference<Target: Block>: Sendable, Hashable, CustomStringConvertible {
    /// A block of the document.
    case block(Target)
    /// An object of the device.
    case device(DeviceLink)
    /// A word in the place of a link, such as `auto`.
    case word(String)
    /// A value that is no block, as JSON, for a link to any value of the document.
    case json(String)

    /// The block, or nil if the link leads to something else.
    public var block: Target? { if case .block(let block) = self { block } else { nil } }

    /// The object of the device, or nil if the link leads to something else.
    public var device: DeviceLink? { if case .device(let link) = self { link } else { nil } }

    public var description: String {
        switch self {
        case .block(let block): block.node.description
        case .device(let link): link.path
        case .word(let word): word
        case .json: "a value of the document"
        }
    }
}

/// A value of a property that can have some types. The documentation of the property names them.
public indirect enum DocumentValue: Sendable, Hashable {
    case text(String)
    case integer(Int)
    case number(Double)
    case flag(Bool)
    case network(IPNetwork)
    case time(Date)
    case list([DocumentValue])
    case map([String: DocumentValue])
    case block(Block)
    case device(DeviceLink)
    /// A value for which the engine publishes no type, as JSON.
    case json(String)

    /// The block, or nil if the value is something else.
    public var block: Block? { if case .block(let block) = self { block } else { nil } }

    /// The object of the device, or nil if the value is something else.
    public var device: DeviceLink? { if case .device(let link) = self { link } else { nil } }
}

extension [String: Block] {
    /// The objects of one class, such as `tenant.objects.of(As3.Application.self)`.
    public func of<T: Block>(_ type: T.Type) -> [String: T] { compactMapValues { $0 as? T } }
}

// The readers of the generated classes. No property starts with `_`, so none hides them.
extension Block {
    final func _read<T>(_ id: String, _ form: (DocumentValue) -> T?) throws(BigipError) -> T? {
        guard let found = bigip_block_value(node.block, id),
            let value = try node.source.value(found.pointee)
        else { return nil }
        guard let result = form(value) else {
            throw .document("type", "\(node): \(id) has another type")
        }
        return result
    }

    final func _need<T>(_ id: String, _ form: (DocumentValue) -> T?) throws(BigipError) -> T {
        guard let result = try _read(id, form) else { throw .document("type", "\(node) has no \(id)") }
        return result
    }

    final func _entries<T>(_ form: (DocumentValue) -> T?) throws(BigipError) -> [String: T] {
        guard let value = try node.source.value(node.block.pointee.others) else { return [:] }
        guard let entries = _Form.map(form)(value) else {
            throw .document("type", "\(node): an entry has another type")
        }
        return entries
    }

    final func _native<T: TypedObject>(_ type: T.Type) throws(BigipError) -> T {
        guard let object = try _natives(limit: 1).first as? T else {
            throw .document("type", "\(node) sets no \(type)")
        }
        return object
    }

    final func _native() throws(BigipError) -> any BigipObject {
        guard let object = try _natives(limit: 1).first else {
            throw .document("type", "\(node) sets no native object")
        }
        return object
    }

    final func _natives(limit: Int = .max) throws(BigipError) -> [any BigipObject] {
        let view = try node.source.view.get()
        let place = text(node.block.pointee.native) ?? node.path
        var found: [any BigipObject] = []
        while found.count < limit, let key = try view.documentObject(at: place, found.count) {
            found.append(try view.object(key))
        }
        return found
    }

    final func _view() throws(BigipError) -> BigipAdaptor.View { try node.source.view.get() }
}

/// The form of each value: a function that gives nil for a value of another form.
enum _Form {
    static func text(_ value: DocumentValue) -> String? { if case .text(let text) = value { text } else { nil } }
    static func integer(_ value: DocumentValue) -> Int? { if case .integer(let number) = value { number } else { nil } }
    static func flag(_ value: DocumentValue) -> Bool? { if case .flag(let flag) = value { flag } else { nil } }
    static func network(_ value: DocumentValue) -> IPNetwork? {
        if case .network(let network) = value { network } else { nil }
    }
    static func time(_ value: DocumentValue) -> Date? { if case .time(let time) = value { time } else { nil } }
    static func json(_ value: DocumentValue) -> String? { if case .json(let json) = value { json } else { nil } }
    static func any(_ value: DocumentValue) -> DocumentValue? { value }

    static func number(_ value: DocumentValue) -> Double? {
        switch value {
        case .integer(let number): Double(number)
        case .number(let number): number
        default: nil
        }
    }

    static func word<W: Word>(_ type: W.Type) -> (DocumentValue) -> W? { { text($0).map { W($0) } } }

    static func block<T: Block>(_ type: T.Type) -> (DocumentValue) -> T? {
        { if case .block(let block) = $0 { block as? T } else { nil } }
    }

    static func reference<T: Block>(_ type: T.Type) -> (DocumentValue) -> Reference<T>? {
        {
            switch $0 {
            case .block(let block): (block as? T).map(Reference.block)
            case .device(let link): .device(link)
            case .text(let word): .word(word)
            case .json(let json): .json(json)
            default: nil
            }
        }
    }

    static func list<T>(_ each: @escaping (DocumentValue) -> T?) -> (DocumentValue) -> [T]? {
        {
            guard case .list(let items) = $0 else { return nil }
            let found = items.compactMap(each)
            return found.count == items.count ? found : nil
        }
    }

    static func map<T>(_ each: (DocumentValue) -> T?) -> (DocumentValue) -> [String: T]? {
        withoutActuallyEscaping(each) { each in
            { value in
                guard case .map(let entries) = value else { return nil }
                let found = entries.compactMapValues(each)
                return found.count == entries.count ? found : nil
            }
        }
    }
}

extension BigipError {
    static func document(_ rule: String, _ message: String) -> BigipError {
        .invalid(ErrorDetail(code: "bigip.document.\(rule)", errorClass: "invalid", message: message))
    }
}

func texts(_ items: UnsafePointer<UnsafePointer<CChar>?>?, _ count: Int) -> [String] {
    UnsafeBufferPointer(start: items, count: count).compactMap { text($0) }
}

/// The document of the library. It lends its blocks and its values.
final class DocumentSource: Sendable {
    let engine: String
    let json: String
    let view: LazyView
    private let handle: Handle
    private let classOf: @Sendable (String) -> Block.Type?

    var pointer: OpaquePointer { handle.pointer }

    init(engine: String, type: String?, json: String, block: @escaping @Sendable (String) -> Block.Type?)
        throws(BigipError)
    {
        self.engine = engine
        self.json = json
        classOf = block
        handle = Handle(
            try make { bigip_document_parse(engine, type, json, $0, $1) }, free: bigip_document_free)
        view = LazyView(engine: engine, json: type == nil ? json : nil)
    }

    func block(_ facts: UnsafePointer<bigip_block>) -> Block {
        let type = text(facts.pointee.class_id).flatMap(classOf) ?? UnknownBlock.self
        return type.init(Node(source: self, block: facts))
    }

    func root() throws(BigipError) -> DocumentValue? {
        guard let root = bigip_document_root(pointer) else { return nil }
        return try value(root.pointee)
    }

    func json(at path: String) -> String {
        var out: UnsafeMutablePointer<CChar>?
        var error: OpaquePointer?
        guard bigip_document_json(pointer, path, &out, &error) == 0, let out else {
            bigip_error_free(error)
            return "null"
        }
        defer { bigip_text_free(out) }
        return String(cString: out)
    }

    /// A value in its own type, or nil for a JSON `null`.
    func value(_ value: bigip_document_value) throws(BigipError) -> DocumentValue? {
        let words = text(value.text) ?? ""
        switch Int(value.type) {
        case BIGIP_DOCUMENT_NOTHING: return nil
        case BIGIP_DOCUMENT_FLAG: return .flag(value.flag)
        case BIGIP_DOCUMENT_INTEGER: return .integer(Int(value.integer))
        case BIGIP_DOCUMENT_NUMBER: return .number(value.number)
        case BIGIP_DOCUMENT_TEXT: return .text(words)
        case BIGIP_DOCUMENT_ADDRESS:
            guard let network = IPNetwork(words) else { throw .document("type", "the address is not valid") }
            return .network(network)
        case BIGIP_DOCUMENT_TIME:
            return .time(
                Date(timeIntervalSince1970: Double(value.integer) + Double(value.nanoseconds) / 1_000_000_000))
        case BIGIP_DOCUMENT_LIST:
            var items: [DocumentValue] = []
            for index in 0..<value.count {
                if let item = try self.value(value.items[index]) { items.append(item) }
            }
            return .list(items)
        case BIGIP_DOCUMENT_MAP:
            var entries: [String: DocumentValue] = [:]
            for index in 0..<value.count {
                if let name = text(value.names[index]) { entries[name] = try self.value(value.items[index]) }
            }
            return .map(entries)
        case BIGIP_DOCUMENT_BLOCK:
            guard let found = bigip_document_block(pointer, words) else {
                throw .document("missing", "the document has no block there")
            }
            return .block(block(found))
        case BIGIP_DOCUMENT_DEVICE:
            return .device(DeviceLink(words, kinds: texts(value.names, value.count), address: text(value.address)))
        case BIGIP_DOCUMENT_ERROR:
            guard let error = value.error else { throw .document("type", "the value is not correct") }
            throw BigipError(ErrorDetail(borrowing: error))
        default: return .json(words)
        }
    }
}

/// The native objects that a whole document sets. The first use reads them.
final class LazyView: @unchecked Sendable {
    private let engine: String
    private let json: String?
    private let lock = NSLock()
    private var view: BigipAdaptor.View?

    init(engine: String, json: String?) {
        self.engine = engine
        self.json = json
    }

    func get() throws(BigipError) -> BigipAdaptor.View {
        guard let json else {
            throw .argument("a block has native objects only in its whole document")
        }
        lock.lock()
        defer { lock.unlock() }
        if let view { return view }
        let found = BigipAdaptor.View(
            taking: try make { bigip_document_view(engine, nil, json, nil, $0, $1) })
        view = found
        return found
    }
}
