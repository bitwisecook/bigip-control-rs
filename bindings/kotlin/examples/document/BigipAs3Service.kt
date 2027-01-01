// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the pool and the certificates of each HTTPS service in an AS3 declaration.
//
// The program reads a file. It does not connect to a device, and it changes nothing.

import io.github.bitwisecook.bigip.document.as3.As3Documents
import io.github.bitwisecook.bigip.document.as3.ServiceHttps
import io.github.bitwisecook.bigip.document.as3.TlsServer
import io.github.bitwisecook.bigip.kotlin.document.all
import io.github.bitwisecook.bigip.kotlin.document.as3.certificate
import io.github.bitwisecook.bigip.kotlin.document.as3.certificates
import io.github.bitwisecook.bigip.kotlin.document.as3.loadBalancingMode
import io.github.bitwisecook.bigip.kotlin.document.as3.pool
import io.github.bitwisecook.bigip.kotlin.document.as3.privateKey
import io.github.bitwisecook.bigip.kotlin.document.as3.serverTLS
import io.github.bitwisecook.bigip.kotlin.document.as3.virtualPort
import io.github.bitwisecook.bigip.kotlin.document.blockOrNull
import io.github.bitwisecook.bigip.kotlin.document.findings
import io.github.bitwisecook.bigip.kotlin.document.node
import java.nio.file.Path
import kotlin.io.path.readText
import kotlin.system.exitProcess

fun main(args: Array<String>) {
    if (args.size != 1) {
        System.err.println("usage: BigipAs3Service declaration.json")
        exitProcess(2)
    }

    // Read the declaration. The library finds each block, each default and each link.
    val declaration = As3Documents.parse(Path.of(args[0]).readText())

    // Show what does not follow the types of AS3. The program continues, because a warning can be
    // correct for another version of AS3.
    declaration.findings.forEach(::println)

    // Take each HTTPS service, in each application of each tenant.
    for (service in declaration.all<ServiceHttps>()) {
        // The declaration does not have to give the port. Its default is then 443.
        println("${service.node}, port ${service.virtualPort}")

        // Follow the link to the pool. It can lead to a pool in the declaration, or to a pool that
        // is already on the device. For the second, blockOrNull is null.
        service.pool?.blockOrNull?.let { println("  pool ${it.node}, ${it.loadBalancingMode}") }

        // The service can use a client SSL profile that is already on the device. The declaration
        // then has no certificate to show.
        val tls = service.serverTLS as? TlsServer ?: continue

        // Each entry has a link to a certificate. The certificate has its key beside it. Do not
        // print the key. Only tell if the declaration gives one.
        for (entry in tls.certificates) {
            val certificate = entry.certificate.blockOrNull ?: continue
            val key = if (certificate.privateKey == null) "without" else "with"
            println("  certificate ${certificate.node}, $key its key")
        }
    }
}
