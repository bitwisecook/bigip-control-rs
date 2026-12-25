// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Shows the pools of a device from a cache, and then from the device. The program connects to a
// device over HTTPS and SSH. It only reads, and it changes nothing. Set BIGIP_HOST, BIGIP_USERNAME,
// BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS first. With BIGIP_TMSH_TRANSPORT=rest, it sends the tmsh
// commands over iControl REST and does not use SSH.

import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.Providers
import io.github.bitwisecook.bigip.kotlin.adaptor.readAt
import io.github.bitwisecook.bigip.kotlin.driver.CachedDriver
import io.github.bitwisecook.bigip.kotlin.driver.DriverList
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.driver.TmshDriver
import io.github.bitwisecook.bigip.kotlin.errors.code
import io.github.bitwisecook.bigip.kotlin.errors.text
import io.github.bitwisecook.bigip.kotlin.model.all
import io.github.bitwisecook.bigip.kotlin.model.ltm.members
import io.github.bitwisecook.bigip.kotlin.model.name
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.model.ltm.Pool
import io.github.bitwisecook.bigip.secret.SecretValue
import io.github.bitwisecook.bigip.transport.CaCertificates
import java.nio.file.Path
import kotlin.system.exitProcess
import kotlin.time.Clock
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlinx.coroutines.runBlocking

fun setting(name: String, fallback: String? = null): String =
    System.getenv(name)?.takeIf { it.isNotEmpty() } ?: fallback ?: throw IllegalArgumentException("Set $name")

fun main(): Unit = runBlocking {
    // Make one driver for each connection. This step does not connect to the device.
    val https = https()
    val rest = RestDriver(https)
    val tmsh = TmshDriver(
        if (setting("BIGIP_TMSH_TRANSPORT", "ssh") == "rest") {
            Connection.shellOverRest(https)
        } else {
            Connection.ssh(
                "${setting("BIGIP_HOST")}:${setting("BIGIP_SSH_PORT", "22")}",
                setting("BIGIP_USERNAME"),
                Path.of(setting("BIGIP_KNOWN_HOSTS")),
            )
        },
    )

    // Put the two drivers in a list. A read uses iControl REST first.
    // The tmsh driver gives what iControl REST does not have.
    val both = DriverList(rest, tmsh)

    // Put a cache in front of the list. It keeps each answer for a maximum of five minutes.
    // The result is a driver, so you can also put it in another list.
    val driver = CachedDriver(both, maxAge = 5.minutes)

    try {
        show(driver)
    } catch (failure: BigipException) {
        // The code of an error does not change between versions, thus a script can use it.
        System.err.println("${failure.code}: ${failure.text}")
        exitProcess(1)
    }
}

suspend fun show(driver: CachedDriver) {
    // The library asks for the password at each login, and does not keep it.
    val providers = Providers.inMemory().credentials { _, _ -> SecretValue.of(setting("BIGIP_PASSWORD")) }

    // Open the device. The adaptor does not know that the driver has a cache.
    Adaptor.open(mapOf("site" to driver), providers).use { adaptor ->
        val device = adaptor.device("site")

        // Load the pools two times. The first load reads from the device.
        // The second load uses the cache and sends no request.
        device.load(Pool::class)
        val view = device.load(Pool::class)

        // Show each pool. The types and the links are the same as without a cache.
        for (pool in view.all<Pool>()) {
            println("${pool.name}: ${pool.members.size} members")
        }

        // Show the age of the data. The view keeps the time at which the device answered.
        view.readAt?.let { println("the data is ${(Clock.System.now() - it).inWholeSeconds} seconds old") }

        // Load the pools from the device again. Use this step when the age of the data is important.
        // The cache keeps the new answer. A write always reads from the device, so it does not need this step.
        val fresh = device.load(Pool::class, maxAge = Duration.ZERO)
        println("the device has ${fresh.all<Pool>().size} pools now")

        // Show what the cache holds, and how many answers it gave.
        for (cache in device.caches()) {
            println("${cache.entries} answers kept, ${cache.hits} given")
        }
    }
}

fun https(): Connection {
    val authority = "${setting("BIGIP_HOST")}:${setting("BIGIP_REST_PORT", "443")}"
    // Give the certificate authority of your company or your lab in BIGIP_CA_FILE if it is not a public one.
    System.getenv("BIGIP_CA_FILE")?.let {
        return Connection.https(authority, setting("BIGIP_USERNAME"), CaCertificates.ofFile(Path.of(it)))
    }
    // The tests use a local server without a certificate that a client can verify. Only for that server,
    // and only if the test asks for it, the connection does not verify the certificate.
    val fixture = setting("BIGIP_HOST") == "127.0.0.1" && setting("BIGIP_REST_TEST_INSECURE", "0") == "1"
    return Connection.https(authority, setting("BIGIP_USERNAME"), verifyTls = !fixture)
}
