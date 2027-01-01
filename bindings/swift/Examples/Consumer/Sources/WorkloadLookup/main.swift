// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipEstate
import BigipTransport

struct LookupOnly: Exchange {
    struct UnexpectedDeviceRequest: Error {}
    func send(_ request: Request) async throws -> Response { throw UnexpectedDeviceRequest() }
}

let driver = try RestDriver(.exchange(LookupOnly()))
let adaptor = try await Adaptor.open(drivers: ["east": driver])
let estate = try CheckedEstate(adaptor: adaptor)
let workload = WorkloadAssociations.WorkloadID(provider: "registry", name: "checkout")
let pool = try adaptor.device("east").key(kind: "ltm/pool", path: "/Tenant/checkout")
let object = WorkloadAssociations.ObjectID(authority: "east", key: pool)
let row = WorkloadAssociations.Match(workload: workload, object: object)
let observed = WorkloadAssociations.Source(source: "registry", revision: "r7", associations: [row])

let report = try await estate.workloadAssociations(.workload(workload)) { selected in
    precondition(selected == .workload(workload))
    return [observed]
}
precondition(report.sources == [observed])
let reverse = try await estate.workloadAssociations(.object(object)) { selected in
    precondition(selected == .object(object))
    return [observed]
}
precondition(reverse.sources == [observed])
print("registry r7 /Tenant/checkout")
