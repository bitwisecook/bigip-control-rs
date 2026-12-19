// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.Providers as JavaProviders
import io.github.bitwisecook.bigip.secret.AsyncSecretResolver
import io.github.bitwisecook.bigip.kotlin.secret.SecretResolver
import java.nio.file.Path
import java.util.Optional
import java.util.concurrent.Executor
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.future.future

/** Runs a task on the thread that gives it: the start of a coroutine, which does no work of the program. */
internal val Direct = Executor { it.run() }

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
