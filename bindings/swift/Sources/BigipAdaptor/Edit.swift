// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipSecret

/// One edit of a transaction, for `Transaction.edit { }`.
public enum Edit: Sendable {
    case set(Key, [String], Value)
    case clear(Key, [String])
    case pending(Key, [String], source: String)
    case add(Key, [String: Value])
    case delete(Key)
    case converge(Key, [String: Desired], managed: [String]? = nil)
    case secret(Key, [String], SecretToken)
}

/// Collects edits.
@resultBuilder
public enum EditBuilder {
    public static func buildExpression(_ edit: Edit) -> [Edit] { [edit] }
    public static func buildBlock(_ parts: [Edit]...) -> [Edit] { parts.flatMap { $0 } }
    public static func buildOptional(_ part: [Edit]?) -> [Edit] { part ?? [] }
    public static func buildEither(first part: [Edit]) -> [Edit] { part }
    public static func buildEither(second part: [Edit]) -> [Edit] { part }
    public static func buildArray(_ parts: [[Edit]]) -> [Edit] { parts.flatMap { $0 } }
}
