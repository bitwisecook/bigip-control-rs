// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Sets the ratio of a pool member on the fixture device, and then sets the old value again. The
// fixture is a small device in memory, thus the program does not need a BIG-IP.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipModel
import BigipTransport

// Make a device with one pool that has two members.
let lab = try FixtureDevice.pool("/P/checkout", members: [("/P/web1:8443", 2), ("/P/web2:8443", 1)])
let adaptor = try await Adaptor.open(["east-a": try RestDriver(.fixture(lab))])
let device = try adaptor.device("east-a")

// Read the pool. This step uses the network on a live device.
let view = try await device.load(Ltm.Pool.named("/P/checkout"))
let pool = try view.object(Ltm.Pool.self, named: "/P/checkout")
for member in try pool.members {
    print("\(member.name) has the ratio \(try member.ratio ?? 1)")
}

// Prepare the change. The block does not send it.
let tx = try device.transaction(requestID: "consumer-1")
try tx.edit(pool) { pool in
    pool.members["web1:8443"].ratio = 5
}

do {
    // Send the change, and wait for the result.
    let outcome = try await tx.commit()
    print("committed: \(outcome.committed), run: \(outcome.run?.id ?? "-")")

    // Set the old ratio again. The library kept it before the change.
    let reverted = try await outcome.revert()
    print("reverted: \(reverted.committed)")
} catch BigipError.inDoubt(let detail) {
    // The connection stopped after the change was sent. Do not send it again. Read the result of
    // the run later.
    print("in doubt: run \(detail.run ?? "-")")
} catch is CancellationError {
    // Only the wait stopped. The run continues.
    print("the wait stopped; the run continues: \(tx.run?.id ?? "-")")
}
