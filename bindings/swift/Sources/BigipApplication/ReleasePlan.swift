// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip

/// The identity of one object in an application plan or estate preview.
public struct PlannedObject: Sendable, Hashable {
    /// The authority that owns this object.
    public let authority: String
    /// The catalogue kind, such as `ltm/pool`.
    public let kind: String
    /// The name recorded by the authority, usually a full path.
    public let name: String

    package init(copying object: bigip_plan_object) {
        authority = planText(object.authority)
        kind = planText(object.kind)
        name = planText(object.name)
    }
}

/// A canary or blue/green release plan calculated from a JSON document.
///
/// Create the plan synchronously. The planner uses no device, credential
/// provider or journal. Each stage describes the proposed traffic changes
/// and the order in which the objects must be ready.
///
/// [Define an application](https://bitwisecook.github.io/bigip-control-rs/docs/guides/application.html) ·
/// [See the deployment sequence](https://bitwisecook.github.io/bigip-control-rs/docs/guides/estate-deployment.html)
public struct ReleasePlan: Sendable, Equatable {
    /// The name from the release document.
    public let application: String
    /// The revision that serves traffic before the release.
    public let blueRevision: String
    /// The revision that serves traffic after promotion.
    public let greenRevision: String
    /// The stages in execution order.
    public let stages: [Stage]

    /// One proposed step in the release.
    public struct Stage: Sendable, Equatable {
        /// The one-based stage number.
        public let number: Int
        /// Whether this stage completes the change to green.
        public let promotion: Bool
        /// The expected estate revision after the stage.
        public let estateRevision: String
        /// The sites whose traffic changes.
        public let allocations: [Allocation]
        /// The proposed object changes in dependency order.
        public let steps: [Step]
    }

    /// The traffic change at a site.
    public struct Allocation: Sendable, Equatable {
        /// The site name.
        public let site: String
        /// The listener whose traffic changes.
        public let ingress: PlannedObject
        /// The targets before this stage.
        public let before: [Target]
        /// The targets after this stage.
        public let after: [Target]
    }

    /// One target and its share of traffic.
    public struct Target: Sendable, Equatable {
        /// The object that receives traffic.
        public let object: PlannedObject
        /// The share in basis points. A value of 10,000 is all the traffic.
        public let basisPoints: UInt16
    }

    /// One object and the dependencies that must be ready first.
    public struct Step: Sendable, Equatable {
        /// The object to change.
        public let object: PlannedObject
        /// Whether this step directs traffic to the object.
        public let activation: Bool
        /// The prerequisites for this object.
        public let requires: [PlannedObject]
    }

    /// Plans a release from JSON bytes. The result owns all copied values.
    ///
    /// Throws `BigipError` on an ABI mismatch or if the planner refuses the
    /// document. The C planner supplies a written reason for document refusal.
    public init(document: [UInt8]) throws(BigipError) {
        try requireABI()
        let arena = Arena()
        var message: UnsafeMutablePointer<CChar>?
        let native = withExtendedLifetime(arena) {
            bigip_plan_release(arena.bytes(document), &message)
        }
        defer { bigip_parse_error_free(message) }
        guard let native else {
            throw .invalid(ErrorDetail(
                code: "bigip.swift.release-plan", errorClass: "invalid",
                message: message.map { String(cString: $0) } ?? "the planner gave no result",
                delivery: "not-sent"))
        }
        defer { bigip_release_plan_free(native) }
        var info = bigip_release_info()
        guard bigip_release_plan_info(native, &info) else { throw missingPlanValue() }
        application = planText(info.application)
        blueRevision = planText(info.blue_revision)
        greenRevision = planText(info.green_revision)
        var copied: [Stage] = []
        for index in 0..<info.stage_count {
            copied.append(try Self.stage(native, index))
        }
        stages = copied
    }

    private static func stage(_ native: OpaquePointer, _ index: Int) throws(BigipError) -> Stage {
        var stage = bigip_release_stage()
        guard bigip_release_stage_at(native, index, &stage) else { throw missingPlanValue() }
        var allocations: [Allocation] = []
        for allocation in 0..<stage.allocation_count {
            allocations.append(try traffic(native, stage: index, allocation: allocation))
        }
        var steps: [Step] = []
        for step in 0..<stage.step_count {
            var value = bigip_release_step()
            guard bigip_release_step_at(native, index, step, &value) else { throw missingPlanValue() }
            var requires: [PlannedObject] = []
            for dependency in 0..<value.requires_count {
                var object = bigip_plan_object()
                guard bigip_release_dependency_at(native, index, step, dependency, &object) else {
                    throw missingPlanValue()
                }
                requires.append(PlannedObject(copying: object))
            }
            steps.append(Step(
                object: PlannedObject(copying: value.object), activation: value.activation,
                requires: requires))
        }
        return Stage(
            number: stage.number, promotion: stage.promotion, estateRevision: planText(stage.estate_revision),
            allocations: allocations, steps: steps)
    }

    private static func traffic(_ native: OpaquePointer, stage: Int, allocation: Int)
        throws(BigipError) -> Allocation
    {
        var value = bigip_release_allocation()
        guard bigip_release_allocation_at(native, stage, allocation, &value) else { throw missingPlanValue() }
        func targets(after: Bool, count: Int) throws(BigipError) -> [Target] {
            var result: [Target] = []
            for index in 0..<count {
                var target = bigip_release_target()
                guard bigip_release_target_at(native, stage, allocation, after, index, &target) else {
                    throw missingPlanValue()
                }
                result.append(Target(object: PlannedObject(copying: target.object), basisPoints: target.basis_points))
            }
            return result
        }
        return Allocation(
            site: planText(value.site), ingress: PlannedObject(copying: value.ingress),
            before: try targets(after: false, count: value.before_count),
            after: try targets(after: true, count: value.after_count))
    }
}

/// Copies text before the native plan or preview releases its storage.
package func planText(_ text: bigip_bytes) -> String {
    String(decoding: UnsafeBufferPointer(start: text.data, count: text.length), as: UTF8.self)
}

private func missingPlanValue() -> BigipError {
    .internal(ErrorDetail(
        code: "bigip.swift.release-plan.result", errorClass: "internal",
        message: "the release plan is incomplete"))
}
