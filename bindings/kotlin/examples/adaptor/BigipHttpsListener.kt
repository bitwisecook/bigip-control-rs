// SPDX-License-Identifier: MIT

// Creates an HTTPS virtual server, changes it and removes it. The program uses a simulated device, so
// it needs no address and no password. It changes only the objects that it creates.

import io.github.bitwisecook.bigip.adaptor.LoadOptions
import io.github.bitwisecook.bigip.adaptor.Value
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.Device
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.model.ltm.edit
import io.github.bitwisecook.bigip.kotlin.model.get
import io.github.bitwisecook.bigip.kotlin.model.ltm.defaultPool
import io.github.bitwisecook.bigip.kotlin.model.ltm.destination
import io.github.bitwisecook.bigip.kotlin.model.ltm.members
import io.github.bitwisecook.bigip.kotlin.model.ltm.ratio
import io.github.bitwisecook.bigip.kotlin.model.ltm.serverName
import io.github.bitwisecook.bigip.kotlin.model.ref
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.model.ltm.Pool
import io.github.bitwisecook.bigip.model.ltm.ProfileClientSsl
import io.github.bitwisecook.bigip.model.ltm.Virtual
import io.github.bitwisecook.bigip.transport.FixtureDevice
import kotlinx.coroutines.runBlocking

const val SERVER = "/Common/192.0.2.21:8080"
val pool = ref<Pool>("/Common/shop")
val tls = ref<ProfileClientSsl>("/Common/shop-tls")
val listener = ref<Virtual>("/Common/shop-https")

suspend fun create(device: Device) {
    // Put all the objects in one transaction. The device creates all of them, or none.
    device.transaction("shop-create").use { tx ->
        // The pool sends the traffic to one web server.
        tx.add(pool, mapOf("load-balancing-mode" to Value.of("round-robin")))
        tx.add(
            pool.ref().part("ltm/pool/members", SERVER),
            mapOf("address" to Value.of("192.0.2.21"), "ratio" to Value.of(1)),
        )

        // The client SSL profile has the site name that a browser asks for.
        // It uses the certificate and key of its parent profile, which each device has.
        tx.add(tls, mapOf("server-name" to Value.of("shop.example.test")))

        // The virtual server receives the HTTPS traffic and sends it to the pool.
        tx.add(
            listener,
            mapOf(
                "destination" to Value.of("/Common/192.0.2.10:443"),
                "ip-protocol" to Value.of("tcp"),
                "default-pool" to Value.of(pool.ref().name()),
            ),
        )
        // The profile is for the connections from the clients.
        tx.add(
            listener.ref().part("ltm/virtual/profiles", tls.ref().name()),
            mapOf("context" to Value.of("clientside")),
        )

        // Read the device, then make sure that nothing blocks the change. The preview writes nothing.
        tx.load()
        val preview = tx.preview()
        check(preview.ready()) { "Not ready: ${preview.blockerCodes()}" }
        // Write the change.
        check(tx.commit().committed)
    }
}

suspend fun show(device: Device) {
    // Read the virtual server again, and follow its link to the pool.
    val view = device.load(LoadOptions.keys(listener.ref()).follow("default-pool"))
    val server = view.get<Virtual>(listener.ref().name())
    // Read the client SSL profile.
    val profile = device.load(tls.ref()).get<ProfileClientSsl>(tls.ref().name())
    // Each line has the address, the site name, and the web server with its ratio.
    for ((name, member) in checkNotNull(server.defaultPool).members) {
        println("${server.destination} ${profile.serverName} -> $name ratio ${member.ratio}")
    }
}

suspend fun change(device: Device) {
    // Change the site name of the profile and the ratio of the member, in one transaction.
    device.transaction("shop-change").use { tx ->
        tx.edit(tls) { serverName = "store.example.test" }
        tx.edit(pool) { members[SERVER].ratio = 3 }
        check(tx.commit().committed)
    }
}

suspend fun remove(device: Device) {
    // Delete the virtual server first, because it uses the profile and the pool.
    device.transaction("shop-remove").use { tx ->
        listOf(listener, tls, pool).forEach { tx.delete(it) }
        check(tx.commit().committed)
    }
}

fun main() = runBlocking {
    // The simulated device has one pool, which belongs to another application.
    FixtureDevice.pool("/Common/other", mapOf("/Common/web9:80" to 1L)).use { simulator ->
        Adaptor.open(mapOf("edge" to RestDriver(Connection.fixture(simulator)))).use { adaptor ->
            val device = adaptor.device("edge")
            create(device)
            show(device)
            change(device)
            show(device)
            remove(device)
            // Read the names again. Only the pool of the other application stays.
            val left = device.names("ltm/virtual") + device.names("ltm/pool")
            println("After the removal: " + left.joinToString(" ") { it.name() })
        }
    }
}
