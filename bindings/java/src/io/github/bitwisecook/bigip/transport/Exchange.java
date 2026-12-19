// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

/**
 * iControl REST exchange that you write with your own HTTP client. Give one to
 * {@link Connection#exchange(Exchange) Connection.exchange}, and the connection to a
 * {@link io.github.bitwisecook.bigip.driver.RestDriver}. The library makes each request, and
 * decodes and checks each response. The connection calls it on a new virtual thread for each
 * request.
 *
 * <p>This exchange uses the HTTP client of the JDK:
 *
 * {@snippet file="transport/BigipDriver.java"}
 */
@FunctionalInterface
public interface Exchange {
    /**
     * Sends one request one time, and returns the response with any status. Add the credentials and a
     * time limit, and do not follow a redirect.
     *
     * <p>If this throws an exception, the library reports that the result is not known. The exception
     * is the cause of the exception of the call.
     * @param request request to send
     * @return the response of the device
     * @throws Exception if there is no response
     */
    RestResponse send(RestRequest request) throws Exception;

    /**
     * Tells whether {@link #send} verifies the certificate of the appliance. The library sends a
     * request with a secret only through an exchange that does, because another host could read it.
     * The library reads this when it makes the connection.
     * @return true if the exchange verifies the certificate, or the appliance is in this process
     */
    default boolean verifiesTls() {
        return false;
    }
}
