// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipDriver
import BigipErrors
import BigipTransport
import CBigip
import Foundation

/// A fixed device-wide round-robin database (RRD).
public enum RRDDataset: Sendable {
    case cpu, memory, throughput, connections

    fileprivate var native: bigip_rrd_dataset {
        switch self {
        case .cpu: bigip_rrd_dataset(BIGIP_RRD_CPU)
        case .memory: bigip_rrd_dataset(BIGIP_RRD_MEMORY)
        case .throughput: bigip_rrd_dataset(BIGIP_RRD_THROUGHPUT)
        case .connections: bigip_rrd_dataset(BIGIP_RRD_CONNECTIONS)
        }
    }
}

/// One bounded AVERAGE history window at whole-second precision.
public struct RRDQuery: Sendable {
    public let dataset: RRDDataset
    /// Exclusive lower timestamp.
    public let start: Date
    /// Inclusive upper timestamp.
    public let end: Date
    /// Requested archive resolution, in seconds.
    public let resolutionSeconds: UInt32

    public init(dataset: RRDDataset, start: Date, end: Date, resolutionSeconds: UInt32) {
        self.dataset = dataset
        self.start = start
        self.end = end
        self.resolutionSeconds = resolutionSeconds
    }
}

/// Values for one consolidated interval, in the sample's column order.
public struct RRDRow: Sendable {
    public let time: Date
    /// The two values. An unknown value is nil.
    public let values: [Double?]
}

/// Owned RRD history from one verified member and software build.
public struct RRDSample: Sendable {
    public let member: String
    public let device: DeviceIdentity
    public let query: RRDQuery
    public let readStartedAt: Date
    public let columns: [String]
    /// Nil if spacing could not be established from the rows.
    public let observedStepSeconds: UInt64?
    public let rows: [RRDRow]

    fileprivate init(copying sample: OpaquePointer, query: RRDQuery) throws {
        let invalid = BigipError.internal(ErrorDetail(
            code: "bigip.swift.rrd-sample", errorClass: "internal",
            message: "the native reader returned an invalid RRD sample"))
        var info = bigip_rrd_info()
        guard bigip_rrd_sample_info(sample, &info) else { throw invalid }

        member = rrdText(info.device.member)
        device = DeviceIdentity(version: rrdText(info.device.version), build: rrdText(info.device.build))
        self.query = query
        readStartedAt = Date(timeIntervalSince1970: Double(info.read_started_at_ms) / 1_000)
        columns = [rrdText(info.columns.0), rrdText(info.columns.1)]
        observedStepSeconds = info.observed_step_seconds.present ? info.observed_step_seconds.value : nil
        rows = try (0..<info.count).map { index in
            var row = bigip_rrd_row()
            guard bigip_rrd_sample_row(sample, index, &row) else { throw invalid }
            return RRDRow(time: Date(timeIntervalSince1970: Double(row.unix_seconds)), values: [
                row.values.0.present ? row.values.0.value : nil,
                row.values.1.present ? row.values.1.value : nil,
            ])
        }
    }
}

private func rrdText(_ value: bigip_bytes) -> String {
    String(decoding: UnsafeBufferPointer(start: value.data, count: value.length), as: UTF8.self)
}

extension RestDriver {
    /// Reads one history window over a trusted connection with REST utility access.
    /// Swift task cancellation ends the wait.
    public func rrdHistory(_ query: RRDQuery, providers: Providers = .inMemory) async throws -> RRDSample {
        guard let start = Int64(exactly: query.start.timeIntervalSince1970),
              let end = Int64(exactly: query.end.timeIntervalSince1970), start > 0, end > start,
              query.resolutionSeconds > 0 else {
            throw BigipError.argument("RRD history requires an increasing whole-second window and a positive resolution")
        }
        var credentials = providers
        credentials.directory = nil
        let provided = try cProviders(credentials)
        let driver = handle
        return try await offThePool { call in
            defer { withExtendedLifetime((driver, provided)) {} }
            var input = bigip_rrd_query(dataset: query.dataset.native, start: UInt64(start),
                                        end: UInt64(end), resolution: query.resolutionSeconds)
            let sample = try make {
                bigip_driver_rrd_history(driver.pointer, provided.pointer, &input, call, $0, $1)
            }
            defer { bigip_rrd_sample_free(sample) }
            return try RRDSample(copying: sample, query: query)
        }
    }
}
