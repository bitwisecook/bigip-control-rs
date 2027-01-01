// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.file.Path
import io.github.bitwisecook.bigip.adaptor.Adaptor
import io.github.bitwisecook.bigip.adaptor.LoadOptions
import io.github.bitwisecook.bigip.adaptor.View
import io.github.bitwisecook.bigip.driver.ArchiveDriver
import io.github.bitwisecook.bigip.kotlin.adaptor.CipherSelection
import io.github.bitwisecook.bigip.kotlin.adaptor.SslSide
import io.github.bitwisecook.bigip.kotlin.adaptor.certificateFindings
import io.github.bitwisecook.bigip.kotlin.adaptor.sslProfileFindings
import io.github.bitwisecook.bigip.transport.Connection

private fun loadTlsView(path: String): View {
    val driver = ArchiveDriver(Connection.file(Path.of(path)))
    return Adaptor.open(mapOf("archive" to listOf(driver))).use { adaptor ->
        adaptor.device("archive").load(LoadOptions.kinds(
            "sys/file/ssl-cert", "ltm/profile/client-ssl", "ltm/profile/server-ssl", "ltm/cipher/group", "ltm/cipher/rule",
        ))
    }
}

fun main(args: Array<String>) {
    val bundle = loadTlsView(args[0]).certificateFindings
    check(bundle.certificates.size == 4 && bundle.unread.isEmpty())
    val leaf = bundle.certificates[1]
    val issuer = bundle.certificates[2]
    check(leaf.path == "/Common/www.crt" && leaf.position == 1L)
    check(leaf.subject == "CN=www.example.test,O=Example,C=AU")
    check(leaf.issuer.contains("Example Issuing CA"))
    check(leaf.expires.seconds() == 1804895999L && leaf.key.algorithm == "ec")
    check(leaf.key.bits == 256u && leaf.key.curve == "prime256v1")
    check(issuer.path == leaf.path && issuer.position == 2L && issuer.key.curve == null)

    val saved = loadTlsView(args[1])
    val files = saved.certificateFindings
    check(files.certificates.isEmpty() && files.unread.size == 3)
    check(files.unread[1].path == "/Common/www.crt" && files.unread[1].reason.isNotEmpty())
    val profiles = saved.sslProfileFindings
    check(profiles.size == 5 && profiles[0].side == SslSide.CLIENTSIDE)
    check(profiles[0].ciphers == CipherSelection.Suites("ECDHE:!RC4"))
    val group = CipherSelection.Group("/Common/pqc")
    check(profiles[1].ciphers == group && profiles[1].postQuantumGroups == listOf("X25519MLKEM768"))
    check(profiles[2].ciphers == group && profiles[2].postQuantumGroups == emptyList<String>())
    check(profiles[3].ciphers == null && profiles[3].postQuantumGroups == null)
    check(profiles[4].side == SslSide.SERVERSIDE && profiles[4].ciphers == CipherSelection.Group("/Common/f5-default"))
    println("Kotlin TLS findings verified")
}
