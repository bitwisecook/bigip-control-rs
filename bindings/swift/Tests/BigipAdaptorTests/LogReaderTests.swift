// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipErrors
import Foundation
import Testing

@Test func auditLogReaderPreservesScopeAcrossChunks() throws {
    let origin = LogReader.Origin(
        source: .audit, authority: "site", member: "machineId:lab", version: "21.1.0.4", build: "0.0.3")
    let reader = try LogReader(origin: origin)
    let date = Date(timeIntervalSince1970: 100.1255)
    let head = Data("Dec 28 04:14:30 foreign-host notice tmsh[4]: 01420002:5: AUDIT - pid=4 status=[Command OK] ".utf8)
    let tail = Data("cmd_data=modify ltm pool /Common/backend description never-retained\n".utf8)
    #expect(try reader.push(head, receivedAt: date).evidence.isEmpty)
    #expect(throws: BigipError.self) {
        try reader.push(Data(count: 16_385), receivedAt: date)
    }
    #expect(throws: BigipError.self) {
        try reader.push(tail, receivedAt: Date(timeIntervalSince1970: -0.5))
    }
    let batch = try reader.push(tail, receivedAt: date)
    reader.close()
    reader.close()
    #expect(throws: BigipError.self) { try reader.interrupted(receivedAt: date) }

    #expect(batch.origin == origin)
    #expect(batch.receivedAt == Date(timeIntervalSince1970: 100.125))
    let hint = try #require(batch.evidence.first)
    #expect(batch.evidence.count == 1)
    #expect(hint.kind == .modified && hint.code == "01420002")
    #expect(hint.pool == "/Common/backend" && hint.member == nil)
    #expect(!String(describing: batch).contains("never-retained"))
}

@Test func ltmLogReaderResynchronizesAfterGaps() throws {
    let reader = try LogReader(origin: .init(
        source: .ltm, authority: "site", member: "machineId:lab", version: "21.1.0.4", build: "0.0.3"))
    let date = Date(timeIntervalSince1970: 100)
    let header = "Dec 24 03:55:37 foreign-host notice mcpd[4]: "
    let tail = "01070638:5: Pool /Common/backend member 192.0.2.20:443 monitor status down.\n"
    #expect(try reader.push(Data(header.utf8), receivedAt: date).evidence.isEmpty)
    let interrupted = try reader.interrupted(receivedAt: date)
    #expect(interrupted.evidence.map(\.kind) == [.interrupted])
    #expect(interrupted.evidence.first?.code == nil)
    #expect(try reader.push(Data(tail.utf8), receivedAt: date).evidence.isEmpty)

    #expect(try reader.push(Data(count: 16_384), receivedAt: date).evidence.isEmpty)
    let batch = try reader.push(Data(("overflow\n" + header + tail).utf8), receivedAt: date)
    #expect(batch.evidence.map(\.kind) == [.oversizeFrame, .monitorDown])
    #expect(batch.evidence.last?.code == "01070638")
    #expect(batch.evidence.last?.pool == "/Common/backend")
    #expect(batch.evidence.last?.member == "192.0.2.20:443")
}
