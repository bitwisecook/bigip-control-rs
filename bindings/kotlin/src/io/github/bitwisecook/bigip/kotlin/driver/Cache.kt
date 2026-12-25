// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.driver

import io.github.bitwisecook.bigip.driver.CachedDriver as JavaCachedDriver
import io.github.bitwisecook.bigip.driver.DriverList as JavaDriverList
import kotlin.time.Duration
import kotlin.time.toJavaDuration

/**
 * Keeps the answers of any [driver], also a list or another cache, in memory only for at most [maxAge].
 * A load can then give data that is not new, which is your choice. It gives no kept answer to a
 * transaction, a readback, an adoption or a recovery, and it keeps no secret and no archive. A write of
 * the adaptor empties it. [maxBytes] is the approximate limit of the memory: the oldest answers go first.
 * A negative age, or a limit that is not positive, throws [IllegalArgumentException].
 */
class CachedDriver(
    val driver: Driver,
    val maxAge: Duration,
    val maxBytes: Long = JavaCachedDriver.DEFAULT_MAX_BYTES,
) : Driver() {
    override val java: JavaCachedDriver = JavaCachedDriver(driver.java, maxAge.toJavaDuration(), maxBytes)
}

/**
 * Makes one driver from [drivers] that reach the same device, in order. They can be caches or other lists.
 * A read uses the first driver that answers, and the next one gives the fields that the first does not
 * give. A write goes through the first driver that can carry it. The list makes sure that all of them
 * reach one device. An empty list throws [IllegalArgumentException].
 */
class DriverList(drivers: List<Driver>) : Driver() {
    /** Makes a list of [drivers], in order. */
    constructor(vararg drivers: Driver) : this(drivers.asList())

    /** The drivers in order. */
    val drivers: List<Driver> = drivers.toList()

    override val java: JavaDriverList = JavaDriverList(this.drivers.map { it.java })
}
