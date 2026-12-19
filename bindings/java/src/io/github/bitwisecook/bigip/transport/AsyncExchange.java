// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import java.util.concurrent.CompletionStage;

/**
 * iControl REST exchange that returns a {@link CompletionStage}, for an HTTP client with callbacks.
 * Give one to {@link Connection#asyncExchange}. The rules of {@link Exchange} apply.
 */
@FunctionalInterface
public interface AsyncExchange {
    /**
     * Sends one request one time. Complete the stage with the response, with any status, or
     * complete it with an exception if there is no response.
     *
     * @param request request to send. It is valid until the stage completes
     * @return the response of the device
     */
    CompletionStage<RestResponse> send(RestRequest request);

    /**
     * Tells whether {@link #send} verifies the certificate of the appliance. The library sends a
     * secret only through an exchange that does.
     *
     * @return true if the exchange verifies the certificate, or the appliance is in this process
     */
    default boolean verifiesTls() {
        return false;
    }
}
