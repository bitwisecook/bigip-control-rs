// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Shows the certificate and the key of each client SSL profile of a virtual server. The program
// reads a UCS archive. It does not connect to a device, and it changes nothing.

import io.github.bitwisecook.bigip.driver.ArchiveFormat
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.errors.NotFoundException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.driver.ArchiveDriver
import io.github.bitwisecook.bigip.kotlin.errors.code
import io.github.bitwisecook.bigip.kotlin.errors.text
import io.github.bitwisecook.bigip.kotlin.model.get
import io.github.bitwisecook.bigip.kotlin.model.ltm.cert
import io.github.bitwisecook.bigip.kotlin.model.ltm.certKeyChain
import io.github.bitwisecook.bigip.kotlin.model.ltm.key
import io.github.bitwisecook.bigip.kotlin.model.ltm.profiles
import io.github.bitwisecook.bigip.kotlin.model.name
import io.github.bitwisecook.bigip.kotlin.model.ofType
import io.github.bitwisecook.bigip.kotlin.model.sys.serialNumber
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.model.ltm.ProfileClientSsl
import io.github.bitwisecook.bigip.model.ltm.Virtual
import java.nio.file.Path
import kotlin.system.exitProcess
import kotlinx.coroutines.runBlocking

fun main(args: Array<String>) {
    if (args.size != 2) {
        System.err.println("usage: BigipCertificatePath ARCHIVE VIRTUAL_SERVER")
        exitProcess(2)
    }
    val (archive, name) = args

    // Open the archive as a device. A live device uses the same steps after this one.
    val driver = ArchiveDriver(Connection.file(Path.of(archive)), ArchiveFormat.UCS)
    val view = Adaptor.open(mapOf("backup" to driver)).use { adaptor ->
        // Load the virtual servers and all the objects on the two paths.
        // This is the only step that reads. The steps after it use the view.
        runBlocking {
            adaptor.device("backup").load(
                Virtual::class,
                follow = listOf("profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"),
            )
        }
    }

    try {
        show(view.get<Virtual>(name))
    } catch (missing: NotFoundException) {
        System.err.println(missing.text)
        exitProcess(1)
    }
}

fun show(server: Virtual) {
    // A virtual server can have many profiles, for example TCP and HTTP.
    // Use only the client SSL profiles, because they hold the certificates for clients.
    for (profile in server.profiles.ofType<ProfileClientSsl>()) {
        // A profile can have more than one pair, for example one for RSA and one for ECDSA.
        for (entry in profile.certKeyChain.values) {
            // Follow the links to the certificate and to the key.
            // A null shows that the profile does not have one.
            val certificate = entry.cert ?: continue
            val key = entry.key ?: continue

            // Show the serial number. The library reads it from the certificate file.
            println("certificate ${certificate.name} ${certificate.serialNumber ?: "-"}")

            // Compare the public key of the certificate with the public key of the key.
            // A key with a passphrase gives an exception, because the archive does not show its public key.
            try {
                println(if (certificate.matches(key)) "the pair matches" else "the pair does not match")
            } catch (error: BigipException) {
                println("no answer: ${error.code}")
            }
        }
    }
}
