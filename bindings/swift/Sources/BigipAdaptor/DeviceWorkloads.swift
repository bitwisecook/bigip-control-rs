// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip
import Foundation

extension Device {
    /// Drafts deployment for one AS3 tenant. AS3 owns that tenant's entire partition.
    /// Drafting makes no device request. Await `Transaction.compare()` before preview.
    public func as3Workload(
        _ document: String, tenant: String, owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        try checkDraftText(document, tenant, owner, requestID ?? "")
        let draft = try make {
            bigip_device_as3_workload(handle.pointer, document, tenant, owner, requestID, $0, $1)
        }
        return Transaction(handle: Handle(draft, free: bigip_transaction_free), device: self)
    }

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

    /// Reads the device-reported state of the native workload's objects.
    public func workloadStatus(_ document: String, placement: [String: String]) async throws -> [WorkloadObjectStatus] {
        try checkDraftText(document)
        let roles = try placementJSON(placement)
        return try await offThePool { call in
            try workloadJSON { bigip_device_workload_status(self.handle.pointer, document, roles, call, $0, $1) }
        }
    }

    /// Reads the installed Declarative Onboarding extension and schema range.
    public func onboardingExtension() async throws -> OnboardingExtension {
        try await offThePool { call in
            try workloadJSON { bigip_device_onboarding_extension(self.handle.pointer, call, $0, $1) }
        }
    }

    /// Reads the proposed scope of a DO document, without field values or writes.
    public func onboardingPreview(_ document: String) async throws -> OnboardingPreview {
        try checkDraftText(document)
        return try await offThePool { call in
            try workloadJSON { bigip_device_onboarding_preview(self.handle.pointer, document, call, $0, $1) }
        }
    }

    /// Reads the current and proposed native field values of a DO document.
    public func onboardingChanges(_ document: String) async throws -> OnboardingChanges {
        try checkDraftText(document)
        return try await offThePool { call in
            try workloadJSON { bigip_device_onboarding_changes(self.handle.pointer, document, call, $0, $1) }
        }
    }

    /// Reads one DO task by UUID.
    public func onboardingTask(_ id: String) async throws -> OnboardingTask {
        try checkDraftText(id)
        return try await offThePool { call in
            try workloadJSON { bigip_device_onboarding_task(self.handle.pointer, id, call, $0, $1) }
        }
    }

    /// Drafts reviewed DO JSON with a versioned document token. Drafting makes no device request.
    public func onboarding(
        reviewed: String, document: SecretToken, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        try checkDraftText(reviewed, requestID ?? "")
        return try tokenDraft(document) {
            bigip_device_onboarding(handle.pointer, reviewed, $0, requestID, $1, $2)
        }
    }

    /// Drafts creation of a classic iApp using a reviewed template and a versioned input token.
    public func iappCreation(
        _ name: String, template: String, generation: UInt64, parameters: SecretToken,
        owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        try checkDraftText(name, template, owner, requestID ?? "")
        return try tokenDraft(parameters) {
            bigip_device_iapp_creation(handle.pointer, name, template, generation, $0, owner, requestID, $1, $2)
        }
    }

    /// Drafts reconfiguration of a classic iApp using a reviewed template and a versioned input token.
    public func iappReconfiguration(
        _ name: String, template: String, generation: UInt64, parameters: SecretToken,
        owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        try checkDraftText(name, template, owner, requestID ?? "")
        return try tokenDraft(parameters) {
            bigip_device_iapp_reconfiguration(handle.pointer, name, template, generation, $0, owner, requestID, $1, $2)
        }
    }

    /// Drafts irreversible retirement of a classic iApp service.
    public func iappRetirement(
        _ name: String, owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        try checkDraftText(name, owner, requestID ?? "")
        let draft = try make { bigip_device_iapp_retirement(handle.pointer, name, owner, requestID, $0, $1) }
        return Transaction(handle: Handle(draft, free: bigip_transaction_free), device: self)
    }

    /// Drafts retirement of a built-in Declarative API application.
    public func declaredRetirement(
        _ path: String, owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        try checkDraftText(path, owner, requestID ?? "")
        let draft = try make { bigip_device_declared_retirement(handle.pointer, path, owner, requestID, $0, $1) }
        return Transaction(handle: Handle(draft, free: bigip_transaction_free), device: self)
    }

    /// Drafts an unbound iApps LX block from a reviewed template and versioned inputs.
    public func iappsLXCreation(
        _ name: String, templateID: String, generation: UInt64, inputs: SecretToken,
        owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        try checkDraftText(name, templateID, owner, requestID ?? "")
        return try tokenDraft(inputs) {
            bigip_device_iapps_lx_creation(handle.pointer, name, templateID, generation, $0, owner, requestID, $1, $2)
        }
    }

    /// Drafts a change to the protected inputs of an existing iApps LX block.
    public func iappsLXInputUpdate(
        _ blockID: String, inputs: SecretToken, owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        try checkDraftText(blockID, owner, requestID ?? "")
        return try tokenDraft(inputs) {
            bigip_device_iapps_lx_input_update(handle.pointer, blockID, $0, owner, requestID, $1, $2)
        }
    }

    /// Action for the lifecycle of an iApps LX block.
    public enum IAppsLXAction: String, Sendable {
        case activate
        case deactivate
        case delete
    }

    /// Drafts an action on an existing iApps LX block.
    public func iappsLXLifecycle(
        _ blockID: String, action: IAppsLXAction, owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        try checkDraftText(blockID, owner, requestID ?? "")
        let draft = try make {
            bigip_device_iapps_lx_lifecycle(handle.pointer, blockID, action.rawValue, owner, requestID, $0, $1)
        }
        return Transaction(handle: Handle(draft, free: bigip_transaction_free), device: self)
    }

    private func tokenDraft(
        _ reference: SecretToken,
        _ draft: (UnsafePointer<bigip_secret_token>,
                  UnsafeMutablePointer<OpaquePointer?>, UnsafeMutablePointer<OpaquePointer?>) -> bigip_result
    ) throws(BigipError) -> Transaction {
        try checkDraftText(reference.secret, reference.source ?? "", reference.version ?? "")
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        var token = bigip_secret_token(
            secret: arena.cString(reference.secret), source: arena.optionalCString(reference.source),
            version: arena.optionalCString(reference.version))
        let made = try make { draft(&token, $0, $1) }
        return Transaction(handle: Handle(made, free: bigip_transaction_free), device: self)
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

private func workloadJSON<Result: Decodable>(
    _ request: (UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>, UnsafeMutablePointer<OpaquePointer?>) -> bigip_result
) throws(BigipError) -> Result {
    var result: UnsafeMutablePointer<CChar>?
    try attempt { request(&result, $0) }
    guard let result else {
        throw BigipError.internal(ErrorDetail(
            code: "bigip.swift.no-workload-result", errorClass: "internal", message: "the device read gave no result"))
    }
    defer { bigip_text_free(result) }
    return try decodeWorkloadReport(Result.self, from: Data(String(cString: result).utf8))
}

func decodeWorkloadReport<Result: Decodable>(
    _ type: Result.Type, from data: Data
) throws(BigipError) -> Result {
    do {
        return try JSONDecoder().decode(type, from: data)
    } catch {
        // Decoding diagnostics can quote the source. Keep that content out of the public error.
        throw BigipError.internal(ErrorDetail(
            code: "bigip.swift.workload-report", errorClass: "internal",
            message: "the SDK could not read the native workload report"))
    }
}
