// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;


/**
 * iControl REST driver that you write with your own HTTP client. Give one to
 * {@link io.github.bitwisecook.bigip.adaptor.Profile#driver(RestDriver) Profile.driver}, or to
 * {@link io.github.bitwisecook.bigip.adaptor.ReadSession#open(RestDriver) ReadSession.open(RestDriver)}. The library makes
 * each request, and decodes and checks each response. {@code Profile.driver} calls it on a new
 * virtual thread for each request.
 *
 * <p>This driver uses the HTTP client of the JDK:
 *
 * {@snippet file="transport/BigipDriver.java"}
 */
@FunctionalInterface
public interface RestDriver {
    /**
     * Sends one request one time, and returns the response with any status. Add the credentials and a
     * time limit, and do not follow a redirect. The session calls this in the thread that uses it.
     *
     * <p>If this throws an exception, the session reports that the result is not known. The exception
     * is the cause of the exception of the session.
     * @param request request to send
     * @return the response of the device
     * @throws Exception if there is no response
     */
    RestResponse send(RestRequest request) throws Exception;

    /**
     * Tells whether {@link #send} verifies the certificate of the appliance. The library sends a
     * request with a secret only through a driver that does, because another host could read it. The
     * library reads this when it opens the session or the writer.
     * @return true if the driver verifies the certificate, or the appliance is in this process
     */
    default boolean verifiesTls() {
        return false;
    }
}
