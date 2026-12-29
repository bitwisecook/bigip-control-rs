// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

@testable import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Foundation
import Testing

@Suite struct WorkloadReportTests {
    @Test func aTaskKeepsOptionalEvidenceAndDoesNotTreatAnUnfamiliarStateAsSuccess() throws {
        let source = #"{"id":"d7b29a78-374f-4d15-ae25-90e23bfc312c","state":"unknown","result_code":null,"rolled_back":false,"message_id":null}"#
        let unknown = try decodeWorkloadReport(OnboardingTask.self, from: Data(source.utf8))
        #expect(unknown.state == .unknown && unknown.resultCode == nil && unknown.messageID == nil)
        let newer = source.replacingOccurrences(of: "unknown", with: "queued")
        #expect(try decodeWorkloadReport(OnboardingTask.self, from: Data(newer.utf8)).state == .unrecognised("queued"))
        let failed = #"{"id":"d7b29a78-374f-4d15-ae25-90e23bfc312c","state":"failed","result_code":422,"rolled_back":true,"message_id":"01070623"}"#
        let result = try decodeWorkloadReport(OnboardingTask.self, from: Data(failed.utf8))
        #expect(result.state == .failed && result.resultCode == 422 && result.rolledBack && result.messageID == "01070623")
        let version = #"{"version":"1.36.0","schema_current":"1.36.0","schema_minimum":"1.0.0"}"#
        let extensionInfo = try decodeWorkloadReport(OnboardingExtension.self, from: Data(version.utf8))
        #expect(extensionInfo.version == "1.36.0" && extensionInfo.schemaMinimum == "1.0.0")
    }

    @Test func aPreviewDistinguishesUnknownHistoryFromEmptyAndPreservesAnInspectionRefusal() throws {
        let source = """
        {"requested":[{"class":"Tenant","name":null,"properties":["hostname"]}],
         "previous":{"state":"unknown"},"observed":{"state":"refused","code":412,"reasons":["rule"]},
         "possible_restores":null,"known_classes":["VLAN"],"side_effects_known":false,
         "side_effects":[{"kind":"module","module":"pem","from":"nominal","to":"none","text":"fixture"}],
         "unknown_variables":["no.such"],"wrong_variables":{"lab.color":"rule"}}
        """
        let unknown = try decodeWorkloadReport(OnboardingPreview.self, from: Data(source.utf8))
        #expect(unknown.previous == .unknown && unknown.possibleRestores == nil)
        #expect(unknown.observed == .refused(code: 412, reasons: ["rule"]))
        #expect(unknown.requested.first?.className == "Tenant" && unknown.requested.first?.name == nil)
        #expect(unknown.sideEffects.first?.module == "pem" && unknown.sideEffects.first?.to == "none")
        #expect(unknown.wrongVariables == ["lab.color": "rule"])
        let empty = source.replacingOccurrences(of: #""unknown""#, with: #""empty""#)
            .replacingOccurrences(of: #""possible_restores":null"#, with: #""possible_restores":[]"#)
        let known = try decodeWorkloadReport(OnboardingPreview.self, from: Data(empty.utf8))
        #expect(known.previous == .empty && known.possibleRestores == [])
    }

    @Test func fieldChangesPreserveKnownOpaqueAndUnreadValuesAndOmitSecrets() throws {
        let source = """
        {"fields":[
          {"paths":["/Common/internal/mtu"],"key":{"kind":"net/vlan","name":"/Common/internal","parent":null},
           "field":"mtu","effect":"change","now":{"state":"known","value":1500},"after":{"state":"known","value":9000}},
          {"paths":["/Common/one/password"],"field":"password","effect":"secret","key":null},
          {"paths":[],"field":"test","effect":"unclear","reason":"not_read","key":null,
           "now":{"state":"unread"},"after":{"state":"opaque","value":{"bits":[null,true,"9007199254740993"]}}},
          {"paths":[],"field":"other","effect":"unclear","key":null,
           "now":{"state":"opaque","value":null},"after":{"state":"null"}}
         ],"unmapped":[{"class":"Route","path":"/Common/exit/localOnly"}]}
        """
        let report = try decodeWorkloadReport(OnboardingChanges.self, from: Data(source.utf8))
        let mtu = try #require(report.fields.first)
        #expect(mtu.key == Key(kind: "net/vlan", name: "/Common/internal"))
        #expect(mtu.now == .known(.integer(1500)) && mtu.after == .known(.integer(9000)))
        #expect(report.fields[1].effect == .secret && report.fields[1].now == nil && report.fields[1].after == nil)
        #expect(report.fields[2].now == .unread && report.fields[2].reason == "not_read")
        #expect(report.fields[2].after == .opaque(.object(["bits": .list([.null, .flag(true), .text("9007199254740993")])])))
        #expect(report.fields[3].now == .opaque(.null) && report.fields[3].after == .null)
        #expect(report.unmapped.first?.className == "Route")
    }

    @Test func aWorkloadStatusKeepsPartIdentityAndAnUnknownReason() throws {
        let source = """
        [{"object":{"kind":"ltm/pool","name":"/P/web","parent":null},"state":"available","no_status":null,
          "availability":"available","enabled":null,"reason":null},
         {"object":{"kind":"ltm/pool/members","name":"/P/n:80","parent":{"kind":"ltm/pool","name":"/P/web"}},
          "state":"unknown","no_status":"not-reported","availability":null,"enabled":null,"reason":null}]
        """
        let report = try decodeWorkloadReport([WorkloadObjectStatus].self, from: Data(source.utf8))
        #expect(report[0].state == .available && report[0].noStatus == nil)
        #expect(report[1].state == .unknown && report[1].noStatus == "not-reported")
        #expect(report[1].object.parent == report[0].object)
        #expect(report[1].availability == nil)
    }

    @Test func malformedReportsUseTheSDKErrorWithoutSourceText() throws {
        let body = #"{"version":"private-fixture-marker","schema_current":42}"#
        do throws(BigipError) {
            _ = try decodeWorkloadReport(OnboardingExtension.self, from: Data(body.utf8))
            Issue.record("The malformed report was accepted")
        } catch {
            guard case .internal(let detail) = error else {
                Issue.record("The binding did not return an internal SDK error")
                return
            }
            #expect(detail.code == "bigip.swift.workload-report")
            #expect(!detail.message.contains("private-fixture-marker"))
        }
    }
}

private actor OnboardingReadFixture: Exchange {
    enum UnexpectedRequest: Error { case request }

    let id = "d7b29a78-374f-4d15-ae25-90e23bfc312c"
    private(set) var paths: [String] = []

    func send(_ request: Request) async throws -> Response {
        guard request.method == "GET" else { throw UnexpectedRequest.request }
        paths.append(request.target)
        let body: String
        let code: UInt16
        switch request.target {
        case "/mgmt/shared/declarative-onboarding/info":
            body = #"[{"version":"1.49.0","schemaCurrent":"1.49.0","schemaMinimum":"1.0.0"}]"#
            code = 200
        case "/mgmt/shared/declarative-onboarding/task/\(id)":
            body = """
            {"id":"\(id)","result":{"status":"ERROR","code":500}}
            """
            code = 500
        default:
            throw UnexpectedRequest.request
        }
        return Response(status: code, headers: [Header("Content-Type", "application/json")], body: Array(body.utf8))
    }
}

extension WorkloadReportTests {
    @Test func publicOnboardingReadsReturnAReportForAnAnsweredFailedTask() async throws {
        let fixture = OnboardingReadFixture()
        let adaptor = try await Adaptor.open(drivers: ["edge": try RestDriver(.exchange(fixture))])
        let device = try adaptor.device("edge")
        let info = try await device.onboardingExtension()
        #expect(info.version == "1.49.0" && info.schemaMinimum == "1.0.0")
        let task = try await device.onboardingTask(fixture.id)
        #expect(task.state == .failed && task.resultCode == 500 && task.id == fixture.id)
        #expect(await fixture.paths == ["/mgmt/shared/declarative-onboarding/info",
                                       "/mgmt/shared/declarative-onboarding/task/\(fixture.id)"])
    }
}
