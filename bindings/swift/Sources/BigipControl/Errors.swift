// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import CBigip

/// The structured fields of one error of the taxonomy.
public struct ErrorDetail: Sendable, Hashable, CustomStringConvertible {
    /// `error`, `in-doubt`, `lost-race` or `partial`.
    public let kind: String
    /// Stable code with a namespace, such as `bigip.preview.changed`.
    public let code: String
    /// Class of the taxonomy, such as `stale` or `unavailable`.
    public let errorClass: String
    /// Message for people. It never has the value of a secret.
    public let message: String
    /// Advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`.
    public let retry: String
    /// Delivery that the transport reported, such as `not-sent` or `maybe-delivered`.
    public let delivery: String?
    /// The one retry question: true if the same call can run again.
    public let retryable: Bool
    /// Run of an error in doubt, or of a wait that stopped after the admission.
    public let run: String?
    /// Attempt of an error in doubt.
    public let attempt: String?
    /// Run that won a lost race.
    public let winner: String?
    /// HTTP status of the device.
    public let nativeStatus: UInt16?
    /// Whole record as JSON, with the outcomes of a partial error.
    public let record: String

    public var description: String { "\(code): \(message)" }

    init(borrowing error: OpaquePointer) {
        kind = text(bigip_error_kind(error)) ?? "error"
        code = text(bigip_error_code(error)) ?? ""
        errorClass = text(bigip_error_class(error)) ?? "internal"
        message = text(bigip_error_message(error)) ?? ""
        retry = text(bigip_error_retry(error)) ?? "never"
        delivery = text(bigip_error_delivery(error))
        retryable = bigip_error_retryable(error)
        run = text(bigip_error_run(error))
        attempt = text(bigip_error_attempt(error))
        winner = text(bigip_error_winner(error))
        let status = bigip_error_native_status(error)
        nativeStatus = status == 0 ? nil : status
        record = text(bigip_error_record(error)) ?? "{}"
    }

    init(code: String, errorClass: String, message: String) {
        kind = "error"
        self.code = code
        self.errorClass = errorClass
        self.message = message
        retry = "never"
        delivery = nil
        retryable = false
        run = nil
        attempt = nil
        winner = nil
        nativeStatus = nil
        record = "{}"
    }
}

/// An error of the library. Each case is one type of the taxonomy, with its fields.
///
/// A cancelled task throws `CancellationError`, never a case of this type. Before the
/// admission, the request ends. After it, the run continues, and `Transaction.run` has it.
public enum BigipError: Error, Sendable, CustomStringConvertible {
    case invalid(ErrorDetail)
    case notLoaded(ErrorDetail)
    case unsupported(ErrorDetail)
    case missingInput(ErrorDetail)
    case unauthenticated(ErrorDetail)
    case denied(ErrorDetail)
    case notFound(ErrorDetail)
    case conflict(ErrorDetail)
    case lostRace(ErrorDetail)
    case stale(ErrorDetail)
    case refused(ErrorDetail)
    case unavailable(ErrorDetail)
    case exhausted(ErrorDetail)
    case deadline(ErrorDetail)
    case cancelled(ErrorDetail)
    case inDoubt(ErrorDetail)
    case partial(ErrorDetail)
    case integrity(ErrorDetail)
    case `internal`(ErrorDetail)

    /// The error of a detail: the kind selects in doubt, lost race and partial, else the class.
    public init(_ detail: ErrorDetail) {
        switch detail.kind {
        case "in-doubt": self = .inDoubt(detail); return
        case "lost-race": self = .lostRace(detail); return
        case "partial": self = .partial(detail); return
        default: break
        }
        switch detail.errorClass {
        case "invalid":
            self = detail.code == "bigip.view.not-loaded" ? .notLoaded(detail) : .invalid(detail)
        case "unsupported": self = .unsupported(detail)
        case "missing-input": self = .missingInput(detail)
        case "unauthenticated": self = .unauthenticated(detail)
        case "denied": self = .denied(detail)
        case "not-found": self = .notFound(detail)
        case "conflict": self = .conflict(detail)
        case "stale": self = .stale(detail)
        case "refused": self = .refused(detail)
        case "unavailable": self = .unavailable(detail)
        case "exhausted": self = .exhausted(detail)
        case "deadline": self = .deadline(detail)
        case "cancelled": self = .cancelled(detail)
        case "integrity": self = .integrity(detail)
        default: self = .internal(detail)
        }
    }

    public var detail: ErrorDetail {
        switch self {
        case .invalid(let d), .notLoaded(let d), .unsupported(let d), .missingInput(let d),
             .unauthenticated(let d), .denied(let d), .notFound(let d), .conflict(let d),
             .lostRace(let d), .stale(let d), .refused(let d), .unavailable(let d),
             .exhausted(let d), .deadline(let d), .cancelled(let d), .inDoubt(let d),
             .partial(let d), .integrity(let d), .internal(let d):
            return d
        }
    }

    /// Stable code with a namespace.
    public var code: String { detail.code }
    /// True if the same call can run again.
    public var retryable: Bool { detail.retryable }
    /// Message for people.
    public var message: String { detail.message }
    public var description: String { detail.description }

    /// Reads an error that the library gave, and frees it.
    static func taking(_ error: OpaquePointer?) -> BigipError {
        guard let error else {
            return .internal(ErrorDetail(
                code: "bigip.swift.no-error", errorClass: "internal",
                message: "the call failed and gave no error"))
        }
        defer { bigip_error_free(error) }
        return BigipError(ErrorDetail(borrowing: error))
    }

    static func argument(_ message: String) -> BigipError {
        .invalid(ErrorDetail(code: "bigip.swift.argument", errorClass: "invalid", message: message))
    }
}

/// Text that the library lends, or nil.
func text(_ pointer: UnsafePointer<CChar>?) -> String? {
    pointer.map { String(cString: $0) }
}

/// Runs a call that can fail, and throws its error.
func attempt(_ body: (UnsafeMutablePointer<OpaquePointer?>) -> bigip_result) throws(BigipError) {
    var error: OpaquePointer?
    if body(&error) != 0 {
        throw BigipError.taking(error)
    }
}

/// Runs a call that gives a handle, and throws its error.
func make(
    _ body: (UnsafeMutablePointer<OpaquePointer?>, UnsafeMutablePointer<OpaquePointer?>) -> bigip_result
) throws(BigipError) -> OpaquePointer {
    var out: OpaquePointer?
    var error: OpaquePointer?
    if body(&out, &error) != 0 {
        throw BigipError.taking(error)
    }
    guard let out else {
        throw BigipError.internal(ErrorDetail(
            code: "bigip.swift.no-handle", errorClass: "internal",
            message: "the call succeeded and gave no handle"))
    }
    return out
}
