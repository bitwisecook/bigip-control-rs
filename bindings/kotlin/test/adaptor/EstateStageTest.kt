// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.transport.FixtureDevice
import kotlinx.coroutines.runBlocking

fun main() {
    val pool = "/P/checkout"
    val member = "/P/web1:8443"
    FixtureDevice.pool(pool, mapOf(member to 2L)).use { fixture ->
        Adaptor.openDrivers(mapOf("east" to RestDriver(Connection.fixture(fixture)))).use { adaptor ->
            adaptor.estate().use { estate ->
                runBlocking {
                    val device = adaptor.device("east")
                    estate.stage("checkout", "stop", listOf("east")).use { stage ->
                        device.transaction().use { draft ->
                            draft.set(device.key("ltm/pool", pool), listOf("members", member, "ratio"), 8L)
                            stage.use(draft)
                        }
                        stage.prepare().use { prepared ->
                            check(estate.status(prepared.id).state() == "prepared")
                            val stopped = prepared.stop()
                            check(stopped.state() == "aborted" && !stopped.decided())
                        }
                    }
                }
                check(fixture.ratio(pool, member).orElseThrow() == 2L)
            }
        }
    }
}
