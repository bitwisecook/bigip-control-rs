// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Sets the ratio of a pool member on the fixture device, then reverts it.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport

let lab = try FixtureDevice.pool("/P/checkout", members: [("/P/web1:8443", 2), ("/P/web2:8443", 1)])
let adaptor = try await Adaptor.open(["east-a": try RestDriver(.fixture(lab))])
let device = try adaptor.device("east-a")
let pool = try device.key(kind: "ltm/pool", path: "/P/checkout")

let view = try await device.load(keys: [pool])
let ratio = view[pool]?.part("/P/web1:8443")?.field("ratio")?.value?.integer ?? -1
print("ratio before: \(ratio)")

let tx = try device.transaction(requestID: "consumer-1")
try tx.set(pool, ["members", "/P/web1:8443", "ratio"], to: 5)
do {
    let outcome = try await tx.commit()
    print("committed: \(outcome.committed), run: \(outcome.run?.id ?? "-")")
    let reverted = try await outcome.revert()
    print("reverted: \(reverted.committed)")
} catch BigipError.inDoubt(let detail) {
    print("in doubt: run \(detail.run ?? "-"); read run.outcome() later")
} catch is CancellationError {
    print("the wait stopped; the run continues: \(tx.run?.id ?? "-")")
}
