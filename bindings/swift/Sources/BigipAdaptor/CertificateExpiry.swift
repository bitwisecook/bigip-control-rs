// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

/// Configured certificate file expiry from one view of a device or archive.
public struct CertificateExpiryInventory: Sendable, Hashable {
    /// An exact Unix timestamp. Seconds are rounded down for negative fractional values.
    public struct Timestamp: Sendable, Hashable {
        public let seconds: Int64
        public let nanoseconds: UInt32

        fileprivate init(_ value: bigip_certificate_timestamp) {
            seconds = value.seconds
            nanoseconds = value.nanoseconds
        }
    }

    /// The reason why a file or its expiry field could not be read.
    public enum UnreadReason: Sendable, Hashable {
        case notRequested
        case notVisible
        case truncated
        case unsupported
        case failed(detail: String?)
        case unknown(code: UInt32)

        fileprivate init(code: UInt32, detail: String?) {
            switch code {
            case BIGIP_CERTIFICATE_NOT_REQUESTED.rawValue: self = .notRequested
            case BIGIP_CERTIFICATE_NOT_VISIBLE.rawValue: self = .notVisible
            case BIGIP_CERTIFICATE_TRUNCATED.rawValue: self = .truncated
            case BIGIP_CERTIFICATE_UNSUPPORTED.rawValue: self = .unsupported
            case BIGIP_CERTIFICATE_READ_FAILED.rawValue: self = .failed(detail: detail)
            default: self = .unknown(code: code)
            }
        }
    }

    /// File-level evidence as recorded by the view.
    public enum Expiry: Sendable, Hashable {
        case expires(Timestamp)
        case presenceUnknown(UnreadReason)
        case unread(UnreadReason)
        case missing
        case invalid
        case outOfRange
        case unavailable
    }

    public struct File: Sendable, Hashable {
        public let key: Key
        public let expiry: Expiry
    }

    /// A source refusal to read the certificate file kind.
    public struct Refusal: Sendable, Hashable {
        public let errorClass: String
        public let code: String
        public let message: String
    }

    public let authority: String
    /// The oldest answer time recorded by the view, when available.
    public let readAt: Timestamp?
    /// Whether the view covered certificate files across all partitions without a refusal.
    public let complete: Bool
    public let refusal: Refusal?
    /// Present or unresolved files in key order. Proven absences are omitted.
    public let files: [File]

    fileprivate init(borrowing report: OpaquePointer) throws(BigipError) {
        authority = text(bigip_certificate_expiry_authority(report)) ?? ""
        complete = bigip_certificate_expiry_complete(report)
        var time = bigip_certificate_timestamp()
        readAt = bigip_certificate_expiry_read_at(report, &time) ? Timestamp(time) : nil
        var denied = bigip_certificate_expiry_refusal_record()
        refusal = bigip_certificate_expiry_refusal(report, &denied)
            ? Refusal(errorClass: text(denied.class_name) ?? "", code: text(denied.code) ?? "",
                      message: text(denied.message) ?? "")
            : nil
        var files: [File] = []
        let count = bigip_certificate_expiry_count(report)
        files.reserveCapacity(count)
        for index in 0..<count {
            var row = bigip_certificate_expiry_row()
            guard bigip_certificate_expiry_at(report, index, &row), let key = row.key else {
                throw .internal(ErrorDetail(
                    code: "bigip.swift.expiry-row", errorClass: "internal",
                    message: "the inventory did not supply the certificate file row"))
            }
            let expiry: Expiry
            switch row.state {
            case BIGIP_CERTIFICATE_EXPIRES.rawValue:
                expiry = .expires(Timestamp(row.expires))
            case BIGIP_CERTIFICATE_PRESENCE_UNKNOWN.rawValue:
                expiry = .presenceUnknown(UnreadReason(code: row.unread_reason, detail: text(row.reason_detail)))
            case BIGIP_CERTIFICATE_EXPIRY_UNREAD.rawValue:
                expiry = .unread(UnreadReason(code: row.unread_reason, detail: text(row.reason_detail)))
            case BIGIP_CERTIFICATE_EXPIRY_MISSING.rawValue: expiry = .missing
            case BIGIP_CERTIFICATE_EXPIRY_INVALID.rawValue: expiry = .invalid
            case BIGIP_CERTIFICATE_EXPIRY_OUT_OF_RANGE.rawValue: expiry = .outOfRange
            default: expiry = .unavailable
            }
            files.append(File(key: Key(borrowing: key), expiry: expiry))
        }
        self.files = files
    }
}

extension View {
    /// Read configured certificate file expiry from this view without I/O.
    ///
    /// Coverage describes the inventory. Each file has its own expiry evidence.
    /// Use a fresh TLS connection to verify which certificate a listener actually serves.
    public func certificateExpiryInventory() throws(BigipError) -> CertificateExpiryInventory {
        let handle = native.handle
        let report = try withExtendedLifetime(handle) { () throws(BigipError) in
            try make { bigip_view_certificate_expiry(handle.pointer, $0, $1) }
        }
        defer { bigip_certificate_expiry_free(report) }
        return try CertificateExpiryInventory(borrowing: report)
    }
}
