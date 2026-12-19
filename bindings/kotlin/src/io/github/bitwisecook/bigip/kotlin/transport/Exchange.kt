// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.transport

import io.github.bitwisecook.bigip.transport.RestRequest
import io.github.bitwisecook.bigip.transport.RestResponse

/**
 * An iControl REST exchange that you write with a suspending HTTP client. Send the request one
 * time, and return the response with any status. Throw if there is no response. Give it to
 * [Connection.exchange].
 */
fun interface Exchange {
    /** Sends one request. The request is valid until the function returns. */
    suspend fun send(request: RestRequest): RestResponse
}
