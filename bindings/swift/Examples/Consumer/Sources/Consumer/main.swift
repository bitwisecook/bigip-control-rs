// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Read, preview, commit and revert one pool-member change on an in-memory fixture.

import BigipAdaptor
import BigipDriver
import BigipModel
import BigipTransport

// Make a pool with two members, and open an adaptor on it. The device is only in memory.
let poolName = "/P/checkout"
let first = "/P/web1:8443"
let second = "/P/web2:8443"
let fixture = try FixtureDevice.pool(poolName, members: [(first, 2), (second, 1)])
let adaptor = try await Adaptor.open(["east-a": try RestDriver(.fixture(fixture))])
let device = try adaptor.device("east-a")

// Load the pool, and read the ratio of the first member.
let view = try await device.load(Ltm.Pool.named(poolName))
let pool = try view.object(Ltm.Pool.self, named: poolName)
let before = try pool.members[first]?.ratio
precondition(before == 2)

// Put the new ratio in the draft, and read the present state for the preview.
let tx = try device.transaction(requestID: "checkout-member-ratio")
try tx.edit(pool) { $0.members["web1:8443"].ratio = 5 }
try await tx.load()
// The preview shows one change. It starts no run, and the device keeps the old ratio.
let proposal = try tx.preview()
precondition(proposal.isReady && proposal.changes.count == 1 && tx.run == nil)
precondition(fixture.ratio(pool: poolName, member: first) == 2)
print("preview: ratio 2 -> 5")

// Commit the change, and read the state of its run from the journal.
let outcome = try await tx.commit()
guard let run = outcome.run else {
    fatalError("The committed outcome must have a run")
}
let admitted = try await adaptor.run(run.id)
let recorded = try await admitted.status()
precondition(outcome.committed && recorded.state == "committed")
precondition(fixture.ratio(pool: poolName, member: first) == 5)
precondition(fixture.ratio(pool: poolName, member: second) == 1)
// The object from the first load keeps its value, because a view does not change.
let captured = try pool.members[first]?.ratio
precondition(captured == before)
print("commit: ratio 5, run committed")

// Revert the change. The other member keeps its ratio all the time.
let inverse = try await outcome.revert()
precondition(inverse.committed)
precondition(fixture.ratio(pool: poolName, member: first) == 2)
precondition(fixture.ratio(pool: poolName, member: second) == 1)
print("revert: ratio 2, neighbour ratio 1")
