// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

/**
 * iControl REST driver that you write with your own HTTP client. Give one to
 * {@link ReadSession#open(RestDriver)}. The library makes each request, and decodes and checks each
 * response.
 *
 * <p>This driver uses the HTTP client of the JDK:
 *
 * {@snippet file="BigipDriver.java"}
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
}
