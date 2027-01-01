// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.driver.ArchiveFormat
import io.github.bitwisecook.bigip.kotlin.adaptor.Estate
import io.github.bitwisecook.bigip.kotlin.driver.ArchiveDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import java.nio.file.Files
import java.nio.file.Path
import java.util.Locale
import kotlinx.coroutines.runBlocking

// Compare an estate with a saved configuration, and show what a deployment would do. The program
// reads two files. It connects to no device and changes nothing.
fun main(args: Array<String>) {
    require(args.size in 2..3) { "usage: BigipEstateReaders MANIFEST.json SNAPSHOT.scf [AUTHORITY]" }
    val manifest = Files.readAllBytes(Path.of(args[0]))
    // The archive takes the place of one device. Give its name as the third argument.
    val archive = ArchiveDriver(Connection.file(Path.of(args[1])), format = ArchiveFormat.SCF)
    val authority = args.getOrElse(2) { "east" }
    // The preview reads each object of the estate from its device.
    val preview = runBlocking { Estate.preview(manifest, mapOf(authority to archive)) }
    // Show the action for each object, for example "create" or "update".
    for (step in preview.steps()) {
        val identity = step.`object`()
        println("preview ${step.action().name.lowercase(Locale.ROOT)} ${identity.authority()} ${identity.name()}")
    }
    // A diagnostic tells which object the preview could not read, and why.
    for (diagnostic in preview.diagnostics()) {
        val identity = diagnostic.`object`()
        println("diagnostic ${identity.authority()} ${identity.name()}: ${diagnostic.message()}")
    }
}
