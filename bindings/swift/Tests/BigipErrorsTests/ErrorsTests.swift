// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The one table of error fixtures, bindings/tests/errors.json, through the Swift binding. Each
// record becomes a BigipError, which a catch matches by its case. The test checks the type, the
// retry answer, the fields and the cause against the table.

import BigipErrors
import CBigip
import Foundation
import Testing

/// The type of the taxonomy of an error, as the table names it.
private func typeName(_ error: BigipError) -> String {
    switch error {
    case .invalid: "InvalidError"
    case .notLoaded: "NotLoadedError"
    case .unsupported: "UnsupportedError"
    case .missingInput: "MissingInputError"
    case .unauthenticated: "UnauthenticatedError"
    case .denied: "DeniedError"
    case .notFound: "NotFoundError"
    case .conflict: "ConflictError"
    case .lostRace: "LostRaceError"
    case .stale: "StaleError"
    case .refused: "RefusedError"
    case .unavailable: "UnavailableError"
    case .exhausted: "ExhaustedError"
    case .deadline: "DeadlineError"
    case .cancelled: "CancelledError"
    case .inDoubt: "InDoubtError"
    case .partial: "PartialError"
    case .integrity: "IntegrityError"
    case .internal: "InternalError"
    }
}

/// The POSIX code of a class, as test_errors.py gives the meaning.
private func expectedPosix(_ record: [String: Any]) -> POSIXErrorCode? {
    let errorClass = record["class"] as? String ?? ""
    if record["kind"] as? String == "in-doubt" || record["kind"] as? String == "partial" { return nil }
    if errorClass == "unavailable" {
        let code = record["code"] as? String ?? ""
        switch code.split(separator: ".").last {
        case "refused": return .ECONNREFUSED
        case "no-reply": return .ETIMEDOUT
        default: return .ECONNRESET
        }
    }
    switch errorClass {
    case "invalid", "missing-input": return .EINVAL
    case "unsupported": return POSIXErrorCode(rawValue: ENOTSUP)
    case "unauthenticated", "denied": return .EACCES
    case "not-found": return .ENOENT
    case "conflict": return .EEXIST
    case "exhausted": return .EAGAIN
    case "cancelled": return .ECANCELED
    default: return nil
    }
}

/// The cases of the table.
private func fixtureCases() throws -> [[String: Any]] {
    let table = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent()
        .appendingPathComponent("../../../tests/errors.json")
        .standardizedFileURL
    let data = try Data(contentsOf: table)
    let root = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    return try #require(root["cases"] as? [[String: Any]])
}

private func optionalText(_ value: Any?, _ key: String) -> String? {
    (value as? [String: Any])?[key] as? String
}

@Suite struct ErrorsTests {
    @Test func eachFixtureGivesItsTypeFieldsAndCause() throws {
        let cases = try fixtureCases()
        #expect(cases.count >= 20)
        for item in cases {
            let name = try #require(item["name"] as? String)
            let record = try #require(item["record"] as? [String: Any])
            let json = try JSONSerialization.data(withJSONObject: record)
            let made = try #require(BigipError(record: String(decoding: json, as: UTF8.self)), "\(name)")

            // A throw and a catch by the case of the type.
            do {
                throw made
            } catch BigipError.inDoubt(let detail) {
                #expect(detail.inDoubt, "\(name)")
                #expect(!detail.retryable, "\(name)")
                #expect(detail.posixCode == nil, "\(name): an error in doubt is never a network failure")
            } catch BigipError.refused(let detail) {
                #expect(detail.step != nil, "\(name): a refused error has no step")
            } catch let error as BigipError {
                #expect(!error.detail.inDoubt, "\(name)")
            }

            let detail = made.detail
            let retry = try #require(record["retry"] as? [String: Any])
            #expect(typeName(made) == item["type"] as? String, "\(name)")
            #expect(made.retryable == item["retryable"] as? Bool, "\(name)")
            #expect(detail.code == record["code"] as? String, "\(name)")
            #expect(detail.errorClass == record["class"] as? String, "\(name)")
            #expect(detail.kind == record["kind"] as? String, "\(name)")
            #expect(detail.retry == retry["advice"] as? String, "\(name)")
            #expect(detail.retryAfter == (retry["seconds"] as? Int).map { .seconds($0) }, "\(name)")
            #expect(detail.delivery == record["delivery"] as? String, "\(name)")
            #expect(detail.inDoubt == (record["kind"] as? String == "in-doubt"), "\(name)")
            #expect(detail.device == optionalText(record["device"], "authority"), "\(name)")
            #expect(detail.source == record["source"] as? String, "\(name)")
            #expect(detail.operation == optionalText(record["operation"], "name"), "\(name)")
            #expect(detail.step == record["step"] as? String, "\(name)")
            #expect(detail.run == record["run"] as? String, "\(name)")
            #expect(detail.winner == record["winner"] as? String, "\(name)")
            #expect(detail.attempts == (record["attempts"] as? [Any])?.count, "\(name)")
            #expect(detail.posixCode == expectedPosix(record), "\(name)")
            #expect(made.cause?.code == optionalText(record["cause"], "code"), "\(name)")
            let outcomes = record["outcomes"] as? [[Any]] ?? []
            #expect(detail.outcomes.map(\.name) == outcomes.map { $0[0] as? String }, "\(name)")
            #expect(detail.outcomes.map { $0.error?.code } == outcomes.map { optionalText($0[1], "code") }, "\(name)")
            if let cause = record["cause"] as? [String: Any] {
                #expect(made.cause?.detail.errorClass == cause["class"] as? String, "\(name)")
            }
        }
    }

    @Test func theLibraryRefusesHeadersOfAnotherVersion() {
        let version = UInt32(BIGIP_ABI_VERSION)
        #expect(bigip_abi_version() == version && bigip_abi_check(version, nil) == 0)
        #expect {
            try attempt { bigip_abi_check(version + 1, $0) }
        } throws: {
            ($0 as? BigipError)?.code == "bigip.abi.version"
        }
    }

    @Test func aTextThatIsNotARecordGivesNoError() {
        #expect(BigipError(record: "not a record") == nil)
    }
}
