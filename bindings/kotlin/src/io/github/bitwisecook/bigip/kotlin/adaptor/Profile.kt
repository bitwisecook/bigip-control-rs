// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.Profile as JavaProfile
import io.github.bitwisecook.bigip.transport.AsyncRestDriver
import io.github.bitwisecook.bigip.transport.FixtureDevice
import io.github.bitwisecook.bigip.transport.RestRequest
import io.github.bitwisecook.bigip.transport.RestResponse
import io.github.bitwisecook.bigip.kotlin.transport.Driver
import java.util.concurrent.CompletionStage
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.future.future

/** How an adaptor reaches one device. The adaptor runs a driver in its own scope. */
sealed class Profile {
    internal abstract fun java(scope: CoroutineScope): JavaProfile

    private class Fixture(val device: FixtureDevice) : Profile() {
        override fun java(scope: CoroutineScope): JavaProfile = JavaProfile.fixture(device)
    }

    private class FixtureTmsh(val device: FixtureDevice) : Profile() {
        override fun java(scope: CoroutineScope): JavaProfile = JavaProfile.tmsh(device)
    }

    private class Ordered(val parts: List<Profile>) : Profile() {
        override fun java(scope: CoroutineScope): JavaProfile = JavaProfile.ordered(parts.map { it.java(scope) })
    }

    private class Archive(val name: String, val content: ByteArray) : Profile() {
        override fun java(scope: CoroutineScope): JavaProfile = JavaProfile.archive(name, content)
    }

    private class Suspending(
        val driver: Driver,
        val verifiesTls: Boolean,
        val dispatcher: CoroutineDispatcher,
    ) : Profile() {
        override fun java(scope: CoroutineScope): JavaProfile =
            JavaProfile.asyncDriver(object : AsyncRestDriver {
                override fun send(request: RestRequest): CompletionStage<RestResponse> =
                    scope.future(dispatcher) { driver.send(request) }

                override fun verifiesTls(): Boolean = verifiesTls
            }, Direct)
    }

    companion object {
        /** Uses the fixture device, for tests. */
        fun fixture(device: FixtureDevice): Profile = Fixture(device)

        /** Uses tmsh of the fixture device, for tests. */
        fun tmsh(device: FixtureDevice): Profile = FixtureTmsh(device)

        /**
         * Uses one device through more than one driver, in this order, such as
         * `Profile.ordered(listOf(Profile.driver(driver), Profile.tmsh(fixture)))`. A read uses the next
         * driver only when the one before it did not send. A write goes through the first driver that
         * carries the whole change. When no driver carries it, it runs as the ordered groups that
         * `preview().groups()` lists, which need [Transaction.acceptOrdered]. An archive is not a
         * driver: [Adaptor.open] refuses it with `bigip.profile.drivers`.
         */
        fun ordered(parts: List<Profile>): Profile = Ordered(parts.toList())

        /** Uses an archive (UCS or SCF) from bytes. It is read-only. */
        fun archive(name: String, content: ByteArray): Profile = Archive(name, content.copyOf())

        /**
         * Uses iControl REST through your driver, on a dispatcher. [verifiesTls] says that the driver
         * verifies the certificate of the appliance: the library sends a secret only through such a driver.
         */
        fun driver(driver: Driver, verifiesTls: Boolean = false, dispatcher: CoroutineDispatcher = Dispatchers.IO): Profile =
            Suspending(driver, verifiesTls, dispatcher)
    }
}
