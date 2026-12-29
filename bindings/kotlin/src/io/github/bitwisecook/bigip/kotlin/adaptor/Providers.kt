// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.Providers as JavaProviders
import io.github.bitwisecook.bigip.secret.AsyncCredentialFunction
import io.github.bitwisecook.bigip.secret.AsyncSecretResolver
import io.github.bitwisecook.bigip.secret.SecretValue
import io.github.bitwisecook.bigip.kotlin.secret.SecretResolver
import java.nio.file.Path
import java.util.Optional
import java.util.concurrent.Executor
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.future.future

/** Runs a task on the thread that gives it: the start of a coroutine, which does no work of the program. */
internal val Direct = Executor { it.run() }

/**
 * Gives the password of an account on an authority at each login, or null if you do not have it.
 * If it throws, the login fails.
 */
fun interface CredentialFunction {
    /** Gives one password. The library clears the bytes of the value after the login. */
    suspend fun password(authority: String, account: String): SecretValue?
}

/** The providers of an adaptor: the journal of the runs, the resolver of secrets and the credentials function. */
class Providers private constructor(
    private val journal: Path?,
    private val secrets: Pair<SecretResolver, CoroutineDispatcher>?,
    private val credentials: Pair<CredentialFunction, CoroutineDispatcher>?,
) {
    /** Gives the providers a resolver, which runs on a dispatcher. The resolver comes last, so it can be a trailing lambda. */
    fun secrets(dispatcher: CoroutineDispatcher = Dispatchers.IO, resolver: SecretResolver): Providers =
        Providers(journal, resolver to dispatcher, credentials)

    /**
     * Gives the providers the credentials function, which runs on a dispatcher. A driver asks it
     * for the password of an account at each login, so a rotation needs no new connection. The
     * function comes last, so it can be a trailing lambda.
     */
    fun credentials(dispatcher: CoroutineDispatcher = Dispatchers.IO, function: CredentialFunction): Providers =
        Providers(journal, secrets, function to dispatcher)

    internal fun java(scope: CoroutineScope): JavaProviders {
        var java = journal?.let { JavaProviders.journal(it) } ?: JavaProviders.inMemory()
        secrets?.let { (resolver, dispatcher) ->
            java = java.asyncSecrets(AsyncSecretResolver { lookup ->
                scope.future(dispatcher) { Optional.ofNullable(resolver.resolve(lookup)) }
            }, Direct)
        }
        credentials?.let { (function, dispatcher) ->
            java = java.asyncCredentials(AsyncCredentialFunction { authority, account ->
                scope.future(dispatcher) { Optional.ofNullable(function.password(authority, account)) }
            }, Direct)
        }
        return java
    }

    // A native connection can ask for credentials after its opening coroutine returns.
    internal fun javaForConnection(): JavaProviders = java(CoroutineScope(SupervisorJob() + Dispatchers.Default))

    companion object {
        /** A journal in memory, which ends with the process. */
        fun inMemory(): Providers = Providers(null, null, null)

        /** A durable journal in a directory. */
        fun journal(directory: Path): Providers = Providers(directory, null, null)
    }
}
