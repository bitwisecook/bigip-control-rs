// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The typed values of database variables, over fixtures/variables/backup.ucs. Run it with -ea and
// -Xcheck:jni, and give it the path of the archive.

import io.github.bitwisecook.bigip.adaptor.View
import io.github.bitwisecook.bigip.driver.ArchiveFormat
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.driver.ArchiveDriver
import io.github.bitwisecook.bigip.kotlin.model.*
import io.github.bitwisecook.bigip.kotlin.model.sys.*
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.model.Address
import io.github.bitwisecook.bigip.model.VariableRange
import io.github.bitwisecook.bigip.model.VariableValue
import io.github.bitwisecook.bigip.model.sys.Db
import java.nio.file.Path
import kotlinx.coroutines.runBlocking

fun same(found: Any?, wanted: Any?) {
    if (found != wanted) throw AssertionError("$found is not $wanted")
}

fun eachValueHasItsOwnType(view: View) {
    val switch = view.get<Db>("lab.switch")
    same(switch.typedValue, VariableValue.Flag(true))
    same(switch.typedDefault, VariableValue.Flag(false))
    same(view.get<Db>("lab.color").typedValue, VariableValue.Text("green"))
    val count = view.get<Db>("lab.count")
    same(count.typedValue, VariableValue.OutsideRange("17"))
    same(count.typedDefault, VariableValue.Number(-1))
    val address = view.get<Db>("lab.address")
    same(address.typedValue, VariableValue.Ip(Address.parse("192.0.2.1%2")))
    same(address.typedDefault, null)
}

fun aSecretGivesOnlyItsRange(view: View) {
    same(view.get<Db>("lab.color").permits.words, listOf("blue", "green"))
    val secret = view.get<Db>("lab.password")
    same(secret.permits.type, VariableRange.Type.TEXT)
    try {
        throw AssertionError("${secret.typedValue}")
    } catch (error: BigipException) {
        same("hunter2" in "$error", false)
    }
}

fun main(args: Array<String>) = runBlocking {
    val driver = ArchiveDriver(Connection.file(Path.of(args[0])), ArchiveFormat.UCS)
    Adaptor.open(mapOf("saved" to driver)).use {
        val view = it.device("saved").load(Db::class)
        eachValueHasItsOwnType(view)
        aSecretGivesOnlyItsRange(view)
    }
    println("variables: ok")
}
