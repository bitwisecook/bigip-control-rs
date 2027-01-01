// SPDX-License-Identifier: MIT

// Read, preview, commit and revert one pool-member change on an in-memory fixture.

import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.model.get
import io.github.bitwisecook.bigip.kotlin.model.ltm.members
import io.github.bitwisecook.bigip.kotlin.model.ltm.ratio
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.model.ltm.Pool
import io.github.bitwisecook.bigip.transport.FixtureDevice
import kotlinx.coroutines.runBlocking

fun main() = runBlocking {
    val poolName = "/P/checkout"
    val first = "/P/web1:8443"
    val second = "/P/web2:8443"
    // Make a pool with two members, and open an adaptor on it. The device is only in memory.
    FixtureDevice.pool(poolName, linkedMapOf(first to 2L, second to 1L)).use { fixture ->
        Adaptor.open(mapOf("east-a" to RestDriver(Connection.fixture(fixture)))).use { adaptor ->
            val device = adaptor.device("east-a")
            val key = device.key("ltm/pool", poolName)
            // Load the pool, and read the ratio of the first member.
            val view = device.load(key)
            val pool = view.get<Pool>(poolName)
            val before = pool.members[first]?.ratio
            check(before == 2L)

            device.transaction("checkout-member-ratio").use { tx ->
                // Put the new ratio in the draft, and read the present state for the preview.
                tx.set(key, listOf("members", first, "ratio"), 5L)
                tx.load()
                // The preview shows one change. It starts no run, and the device keeps the old
                // ratio.
                val proposal = tx.preview()
                check(proposal.ready() && proposal.changes().size == 1 && tx.run == null)
                check(fixture.ratio(poolName, first).orElseThrow() == 2L)
                println("preview: ratio 2 -> 5")

                // Commit the change, and read the state of its run from the journal.
                val outcome = tx.commit()
                val recorded = adaptor.run(outcome.run.id).status()
                check(outcome.committed && recorded.state() == "committed")
                check(fixture.ratio(poolName, first).orElseThrow() == 5L)
                check(fixture.ratio(poolName, second).orElseThrow() == 1L)
                // The view from the first load keeps its value, because a view does not change.
                check(pool.members[first]?.ratio == before)
                println("commit: ratio 5, run committed")

                // Revert the change. The other member keeps its ratio all the time.
                val inverse = outcome.revert()
                check(inverse.committed)
                check(fixture.ratio(poolName, first).orElseThrow() == 2L)
                check(fixture.ratio(poolName, second).orElseThrow() == 1L)
                println("revert: ratio 2, neighbour ratio 1")
            }
        }
    }
}
