// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin

import io.github.bitwisecook.bigip.adaptor.Profile as JavaProfile
import io.github.bitwisecook.bigip.adaptor.Providers as JavaProviders
import io.github.bitwisecook.bigip.secret.AsyncSecretResolver
import io.github.bitwisecook.bigip.secret.SecretLookup
import io.github.bitwisecook.bigip.secret.SecretValue
import io.github.bitwisecook.bigip.transport.AsyncRestDriver
import io.github.bitwisecook.bigip.transport.FixtureDevice
import io.github.bitwisecook.bigip.transport.RestRequest
import io.github.bitwisecook.bigip.transport.RestResponse
import java.nio.file.Path
import java.util.Optional
import java.util.concurrent.CompletionStage
import java.util.concurrent.Executor
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.future.future

/** Runs a task on the thread that gives it: the start of a coroutine, which does no work of the program. */
internal val Direct = Executor { it.run() }

/**
 * An iControl REST driver that you write with a suspending HTTP client. Send the request one time,
 * and return the response with any status. Throw if there is no response.
 */
fun interface Driver {
    /** Sends one request. The request is valid until the function returns. */
    suspend fun send(request: RestRequest): RestResponse
}

/** Gets secrets from one place. Return null if this place does not have the secret, and throw if it cannot answer. */
fun interface SecretResolver {
    /** Gets one secret, just before the send. */
    suspend fun resolve(lookup: SecretLookup): SecretValue?
}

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

/** The providers of an adaptor: the journal of the runs, and the resolver of secrets. */
class Providers private constructor(
    private val journal: Path?,
    private val secrets: SecretResolver?,
    private val dispatcher: CoroutineDispatcher,
) {
    /** Gives the providers a resolver, which runs on a dispatcher. The resolver comes last, so it can be a trailing lambda. */
    fun secrets(dispatcher: CoroutineDispatcher = Dispatchers.IO, resolver: SecretResolver): Providers =
        Providers(journal, resolver, dispatcher)

    internal fun java(scope: CoroutineScope): JavaProviders {
        val base = journal?.let { JavaProviders.journal(it) } ?: JavaProviders.inMemory()
        val resolver = secrets ?: return base
        return base.asyncSecrets(AsyncSecretResolver { lookup ->
            scope.future(dispatcher) { Optional.ofNullable(resolver.resolve(lookup)) }
        }, Direct)
    }

    companion object {
        /** A journal in memory, which ends with the process. */
        fun inMemory(): Providers = Providers(null, null, Dispatchers.IO)

        /** A durable journal in a directory. */
        fun journal(directory: Path): Providers = Providers(directory, null, Dispatchers.IO)
    }
}
