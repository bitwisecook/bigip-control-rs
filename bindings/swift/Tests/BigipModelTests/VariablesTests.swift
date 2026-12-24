// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The value of a database variable in its own type.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipModel
import BigipTransport
import Foundation
import Testing

private let archive = URL(filePath: #filePath)
    .appending(path: "../../../../../fixtures/variables/backup.ucs").standardizedFileURL.path

private func variables(_ connection: Connection, _ format: ArchiveFormat) async throws -> [String: Sys.Db] {
    let driver = try ArchiveDriver(connection, format: format)
    let view = try await Adaptor.open(["saved": driver]).device("saved").load(Sys.Db.self)
    return Dictionary(uniqueKeysWithValues: try view.all(Sys.Db.self).map { ($0.name, $0) })
}

@Suite struct VariablesTests {
    @Test func eachValueAndDefaultHasItsOwnType() async throws {
        let found = try await variables(.file(archive), .ucs)
        #expect(try found["lab.switch"]?.value == "enable")
        let address = try #require(Address("192.0.2.1%2"))
        let expected: [(String, VariableValue?, VariableValue?)] = [
            ("lab.switch", .flag(true), .flag(false)),
            ("lab.color", .text("green"), .text("blue")),
            ("lab.count", .outsideRange("17"), .number(-1)),
            ("lab.large", .number(7), .largeNumber(.max)),
            ("lab.address", .address(address), nil),
        ]
        for (name, value, preset) in expected {
            let variable = try #require(found[name])
            #expect(try variable.typedValue == value)
            #expect(try variable.typedDefault == preset)
        }
    }

    @Test func theDeviceGivesTheRange() async throws {
        let found = try await variables(.file(archive), .ucs)
        let color = try #require(try found["lab.color"]?.permits)
        #expect(color.limits == .words(["blue", "green"]))
        #expect(color.description == "one of blue, green")
        #expect(try found["lab.count"]?.permits.limits == .integer(min: -1, max: 16))
        #expect(try found["lab.address"]?.permits.limits == .address)
    }

    @Test func theValueOfASecretIsAnErrorWithoutTheValue() async throws {
        let secret = try #require(try await variables(.file(archive), .ucs)["lab.password"])
        let error = #expect(throws: BigipError.self) { try secret.typedValue }
        #expect(!String(reflecting: error).contains("hunter2"))
        guard case .text = try secret.permits.limits else {
            Issue.record("the range of a secret is not a text")
            return
        }
    }

    @Test func anSCFGivesNoRange() async throws {
        let text = "#TMSH-VERSION: 21.1.0\n\nsys db lab.switch {\n    value \"enable\"\n}\n"
        let connection = try Connection.bytes(name: "saved.scf", content: Array(text.utf8))
        let variable = try #require(try await variables(connection, .scf)["lab.switch"])
        #expect(try variable.value == "enable")
        #expect(throws: BigipError.self) { try variable.typedValue }
        #expect(throws: BigipError.self) { try variable.typedDefault }
        let error = #expect(throws: BigipError.self) { try variable.permits }
        #expect(error?.code == "bigip.view.not-provided")
    }
}
