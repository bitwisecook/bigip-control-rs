// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip
import Foundation

extension Device {
    /// Compiles a native YAML or JSON workload for this device. The placement
    /// maps workload roles to authority names. Drafting makes no device request.
    public func workload(
        _ document: String, placement: [String: String], requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        try checkDraftText(document, requestID ?? "")
        let roles = try placementJSON(placement)
        let draft = try make { bigip_device_workload(handle.pointer, document, roles, requestID, $0, $1) }
        return Transaction(handle: Handle(draft, free: bigip_transaction_free), device: self)
    }

    /// Reads the device-reported state of the native workload's objects as JSON.
    public func workloadStatus(_ document: String, placement: [String: String]) async throws -> String {
        try checkDraftText(document)
        let roles = try placementJSON(placement)
        return try await offThePool { call in
            try workloadJSON { bigip_device_workload_status(self.handle.pointer, document, roles, call, $0, $1) }
        }
    }

    /// Reads the installed Declarative Onboarding extension and schema range as JSON.
    public func onboardingExtension() async throws -> String {
        try await offThePool { call in
            try workloadJSON { bigip_device_onboarding_extension(self.handle.pointer, call, $0, $1) }
        }
    }

    /// Reads the proposed scope of a DO document as JSON, without field values or writes.
    public func onboardingPreview(_ document: String) async throws -> String {
        try checkDraftText(document)
        return try await offThePool { call in
            try workloadJSON { bigip_device_onboarding_preview(self.handle.pointer, document, call, $0, $1) }
        }
    }

    /// Reads the current and proposed native field values of a DO document as JSON.
    public func onboardingChanges(_ document: String) async throws -> String {
        try checkDraftText(document)
        return try await offThePool { call in
            try workloadJSON { bigip_device_onboarding_changes(self.handle.pointer, document, call, $0, $1) }
        }
    }

    /// Reads one DO task by UUID and returns its status as JSON.
    public func onboardingTask(_ id: String) async throws -> String {
        try checkDraftText(id)
        return try await offThePool { call in
            try workloadJSON { bigip_device_onboarding_task(self.handle.pointer, id, call, $0, $1) }
        }
    }

    /// Drafts reviewed DO JSON with a versioned document token. Drafting makes no device request.
    public func onboarding(
        reviewed: String, document: SecretToken, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        try checkDraftText(reviewed, document.secret, document.source ?? "", document.version ?? "", requestID ?? "")
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        var token = bigip_secret_token(
            secret: arena.cString(document.secret), source: arena.optionalCString(document.source),
            version: arena.optionalCString(document.version))
        let draft = try make { bigip_device_onboarding(handle.pointer, reviewed, &token, requestID, $0, $1) }
        return Transaction(handle: Handle(draft, free: bigip_transaction_free), device: self)
    }
}

private func checkDraftText(_ values: String...) throws(BigipError) {
    guard !values.contains(where: { $0.utf8.contains(0) }) else {
        throw BigipError.invalidArgument("workload and onboarding arguments must not contain NUL")
    }
}

private func placementJSON(_ placement: [String: String]) throws(BigipError) -> String {
    do {
        return String(decoding: try JSONEncoder().encode(placement), as: UTF8.self)
    } catch {
        throw BigipError.invalidArgument("could not encode the workload placement")
    }
}

private func workloadJSON(
    _ request: (UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>, UnsafeMutablePointer<OpaquePointer?>) -> bigip_result
) throws(BigipError) -> String {
    var result: UnsafeMutablePointer<CChar>?
    try attempt { request(&result, $0) }
    guard let result else {
        throw BigipError.internal(ErrorDetail(
            code: "bigip.swift.no-workload-result", errorClass: "internal", message: "the device read gave no result"))
    }
    defer { bigip_text_free(result) }
    return String(cString: result)
}
