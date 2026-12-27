// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import CBigip

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// One item of a partial error, such as a participant of an estate.
public struct ErrorOutcome: Sendable, Hashable {
    public let name: String
    /// The error of the item, or nil if the item succeeded.
    public let error: BigipError?
}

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
    /// Name of the operation, such as `adaptor.commit`.
    public let operation: String?
    /// Authority of the device.
    public let device: String?
    /// Layer and driver, such as `driver:rest`.
    public let source: String?
    /// Native step that the device refused. A refused error has it.
    public let step: String?
    /// Delay of `after-delay` advice.
    public let retryAfter: Duration?
    /// Number of failed tries of the exchange.
    public let attempts: Int
    /// True for an error in doubt: an effect was possibly applied. Never send again.
    public let inDoubt: Bool
    /// The nearest POSIX code of the class, such as `ECONNREFUSED` for an unavailable error. An
    /// error in doubt and a partial error have none, because they are never a network failure.
    public let posixCode: POSIXErrorCode?
    /// The error of the layer below.
    public let cause: BigipError?
    /// Each item of a partial error. Other errors have none.
    public let outcomes: [ErrorOutcome]
    /// Whole record as JSON.
    public let record: String

    public var description: String { "\(code): \(message)" }

    package init(borrowing error: OpaquePointer) {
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
        operation = text(bigip_error_operation(error))
        device = text(bigip_error_device(error))
        source = text(bigip_error_source(error))
        step = text(bigip_error_step(error))
        let seconds = bigip_error_retry_after(error)
        retryAfter = seconds == 0 ? nil : .seconds(Int64(clamping: seconds))
        attempts = Int(bigip_error_attempts(error))
        inDoubt = bigip_error_is_in_doubt(error)
        let number = bigip_error_errno(error)
        posixCode = inDoubt || kind == "partial" || number == 0 ? nil : POSIXErrorCode(rawValue: number)
        cause = bigip_error_cause(error).map { BigipError(ErrorDetail(borrowing: $0)) }
        outcomes = (0..<bigip_error_outcome_count(error)).map { index in
            ErrorOutcome(
                name: text(bigip_error_outcome_name(error, index)) ?? "",
                error: bigip_error_outcome_error(error, index).map { BigipError(ErrorDetail(borrowing: $0)) })
        }
        record = text(bigip_error_record(error)) ?? "{}"
    }

    package init(
        kind: String = "error", code: String, errorClass: String, message: String,
        retry: String = "never", delivery: String? = nil
    ) {
        self.kind = kind
        self.code = code
        self.errorClass = errorClass
        self.message = message
        self.retry = retry
        self.delivery = delivery
        retryable = false
        run = nil
        attempt = nil
        winner = nil
        nativeStatus = nil
        operation = nil
        device = nil
        source = nil
        step = nil
        retryAfter = nil
        attempts = 0
        inDoubt = kind == "in-doubt"
        posixCode = nil
        cause = nil
        outcomes = []
        record = "{}"
    }
}

/// An error of the library. Each case is one type of the taxonomy, with its fields.
///
/// A cancelled task throws `CancellationError`, never a case of this type. Before the
/// admission, the request ends. After it, the run continues, and `Transaction.run` has it.
public indirect enum BigipError: Error, Sendable, Hashable, CustomStringConvertible {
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

    /// The error of a record from `ErrorDetail.record`, such as a record from another process,
    /// or nil if the text is not the record of an error.
    public init?(record: String) {
        guard let error = bigip_error_from_record(record) else { return nil }
        defer { bigip_error_free(error) }
        self.init(ErrorDetail(borrowing: error))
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
    /// The error of the layer below.
    public var cause: BigipError? { detail.cause }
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

    package static func argument(_ message: String) -> BigipError {
        .invalid(ErrorDetail(code: "bigip.swift.argument", errorClass: "invalid", message: message))
    }
}

// The errors of the generated structs of `BigipModel`.
extension BigipError {
    /// `bigip.view.not-loaded`: the load did not read a field of a kind, or its value is opaque.
    /// Load the field, then read again.
    public static func notLoaded(field: String, of kind: String, reason: String) -> BigipError {
        .notLoaded(ErrorDetail(
            kind: "error", code: "bigip.view.not-loaded", errorClass: "invalid",
            message: "\(kind) \(field): \(reason); load it with Device.load", retry: "refresh",
            delivery: "not-sent"))
    }

    /// `bigip.swift.argument`: an argument that the binding refuses before it calls the library,
    /// such as an observation of another kind.
    public static func invalidArgument(_ message: String) -> BigipError {
        argument(message)
    }
}

/// Text that the library lends, or nil.
package func text(_ pointer: UnsafePointer<CChar>?) -> String? {
    pointer.map { String(cString: $0) }
}

/// Runs a call that can fail, and throws its error.
package func attempt(_ body: (UnsafeMutablePointer<OpaquePointer?>) -> bigip_result) throws(BigipError) {
    var error: OpaquePointer?
    if body(&error) != 0 {
        throw BigipError.taking(error)
    }
}

/// The error of a library that is not from the release of the headers, or nil. The first call that
/// makes a handle checks it.
private let abiMismatch: BigipError? = {
    do throws(BigipError) {
        try attempt { bigip_abi_check(UInt32(BIGIP_ABI_VERSION), $0) }
        return nil
    } catch {
        return error
    }
}()

/// Checks the common ABI before a handle call with a legacy error output.
package func requireABI() throws(BigipError) {
    if let abiMismatch { throw abiMismatch }
}

/// Runs a call that gives a handle, and throws its error.
package func make(
    _ body: (UnsafeMutablePointer<OpaquePointer?>, UnsafeMutablePointer<OpaquePointer?>) -> bigip_result
) throws(BigipError) -> OpaquePointer {
    try requireABI()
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
