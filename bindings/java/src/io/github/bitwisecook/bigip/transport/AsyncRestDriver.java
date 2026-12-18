// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import java.util.concurrent.CompletionStage;

/**
 * iControl REST driver that returns a {@link CompletionStage}, for an HTTP client with callbacks.
 * Give one to {@code Profile.driver}. The rules of {@link RestDriver} apply.
 */
@FunctionalInterface
public interface AsyncRestDriver {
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
     * secret only through a driver that does.
     *
     * @return true if the driver verifies the certificate, or the appliance is in this process
     */
    default boolean verifiesTls() {
        return false;
    }
}
