// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipEstate
import BigipTransport

// Ask your own register which objects belong to a workload. This exchange refuses all requests, to
// show that the lookup does not read the device.
struct LookupOnly: Exchange {
    struct UnexpectedDeviceRequest: Error {}
    func send(_ request: Request) async throws -> Response { throw UnexpectedDeviceRequest() }
}

// Open an estate with one device.
let driver = try RestDriver(.exchange(LookupOnly()))
let adaptor = try await Adaptor.open(drivers: ["east": driver])
let estate = try CheckedEstate(adaptor: adaptor)
// A match connects a workload of the register with an object of a device.
let workload = WorkloadAssociations.WorkloadID(provider: "registry", name: "checkout")
let pool = try adaptor.device("east").key(kind: "ltm/pool", path: "/Tenant/checkout")
let object = WorkloadAssociations.ObjectID(authority: "east", key: pool)
let row = WorkloadAssociations.Match(workload: workload, object: object)
let observed = WorkloadAssociations.Source(source: "registry", revision: "r7", associations: [row])

// Find the objects of the workload. This function takes the place of a call to your register.
let report = try await estate.workloadAssociations(.workload(workload)) { selected in
    precondition(selected == .workload(workload))
    return [observed]
}
precondition(report.sources == [observed])
// Find the workloads of the object.
let reverse = try await estate.workloadAssociations(.object(object)) { selected in
    precondition(selected == .object(object))
    return [observed]
}
precondition(reverse.sources == [observed])
print("registry r7 /Tenant/checkout")
