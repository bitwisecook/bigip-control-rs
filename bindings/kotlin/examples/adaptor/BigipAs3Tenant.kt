// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Shows what AS3 changes for one tenant, and deploys the tenant. The program needs a BIG-IP with
// AS3, and the account of an administrator. Without --apply, it changes no object of the tenant.
// With --apply, it changes the device. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.

import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.Device
import io.github.bitwisecook.bigip.kotlin.adaptor.Providers
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.errors.code
import io.github.bitwisecook.bigip.kotlin.errors.text
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.secret.SecretValue
import java.nio.file.Files
import java.nio.file.Path
import kotlin.system.exitProcess
import kotlinx.coroutines.runBlocking

fun main(args: Array<String>) {
    val apply = args.size == 3 && args[2] == "--apply"
    if (args.size != 2 && !apply) {
        System.err.println("usage: BigipAs3Tenant DECLARATION TENANT [--apply]")
        exitProcess(2)
    }

    // Read the declaration from the file. A secret must be a token, for example
    // {"secret": "probe", "version": "1"}.
    val declaration = Files.readString(Path.of(args[0]))

    // Connect to the device with HTTPS. The library calls the function when it must log in.
    val https = Connection.https(System.getenv("BIGIP_HOST"), System.getenv("BIGIP_USERNAME"))
    val providers = Providers.inMemory()
        .credentials { _, _ -> SecretValue.of(System.getenv("BIGIP_PASSWORD")) }
    Adaptor.open(mapOf("site" to RestDriver(https)), providers).use { adaptor ->
        runBlocking { deploy(adaptor.device("site"), declaration, args[1], apply) }
    }
}

suspend fun deploy(device: Device, declaration: String, tenant: String, apply: Boolean) {
    // Make a transaction for one tenant. AS3 owns the full partition of the tenant. The owner is the
    // name of your application. No other owner can change the partition after this.
    device.as3Workload(declaration, tenant, owner = "example-shop").use { change ->
        // Compare the declaration with the device. AS3 changes no object of the tenant. AS3 keeps a
        // record of the comparison, so the account must have permission to change the device.
        change.compare()

        // Show each object that AS3 makes, changes or deletes. AS3 deletes an object that is in the
        // partition and not in the declaration.
        for (review in change.tenantReviews()) {
            println("AS3 ${review.version()}")
            for (item in review.changes()) {
                // AS3 encrypts each secret again, so no comparison shows if a secret is another one.
                val effect = if (item.onlySecrets()) "can't compare the secret of" else item.effectText()
                println("$effect ${item.key().kind()} ${item.key().name()}")
            }
        }

        // Show the reasons that stop the change, and the steps without an undo. A device that the
        // laboratory did not test gives the code bigip.qualify.capability.
        val preview = change.preview()
        preview.blockers().forEach { println("stopped: ${it.code}: ${it.text}") }
        preview.irreversible().forEach { println("no undo: ${it.text}") }

        // Deploy the tenant. The library compares the stored declaration again before the request. A
        // change of a different program after the preview gives an error, and the device stays the same.
        if (apply) println("committed: ${change.commit().committed}")
    }
}
