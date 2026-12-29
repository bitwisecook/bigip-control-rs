// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.Estate as JavaEstate
import io.github.bitwisecook.bigip.kotlin.driver.Driver
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.withContext

/** The steps in dependency order and the diagnostics for reads that failed. */
typealias EstatePreview = JavaEstate.DriverPreview

/**
 * Compares an estate manifest with the observations of its authorities.
 *
 * <a href="../../../../bindings/kotlin/docs/application-and-estate.html#preview-an-estate">Run the estate preview fixture</a>.
 */
object Estate {
    /**
     * Reads each source through its [Driver]. This call suspends and runs the reads on the I/O
     * dispatcher. It admits no run. A missing driver or failed read can block dependent steps.
     *
     * Cancellation prevents delivery of the result. A read in progress can continue until it
     * returns. Keep the drivers open until this call returns or throws.
     *
     * @param manifest the estate manifest as UTF-8 JSON
     * @param drivers one driver per authority, with keys that match the manifest
     * @param providers the credentials and secret resolver used for the reads
     */
    suspend fun preview(
        manifest: ByteArray,
        drivers: Map<String, Driver>,
        providers: Providers = Providers.inMemory(),
    ): EstatePreview = withContext(Dispatchers.IO) {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            JavaEstate.preview(manifest, drivers.mapValues { listOf(it.value.java) }, providers.java(scope))
        } finally {
            scope.cancel()
        }
    }
}
