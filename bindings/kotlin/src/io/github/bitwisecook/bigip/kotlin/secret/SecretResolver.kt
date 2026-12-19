// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.secret

import io.github.bitwisecook.bigip.secret.SecretLookup
import io.github.bitwisecook.bigip.secret.SecretValue

/** Gets secrets from one place. Return null if this place does not have the secret, and throw if it cannot answer. */
fun interface SecretResolver {
    /** Gets one secret, just before the send. */
    suspend fun resolve(lookup: SecretLookup): SecretValue?
}
