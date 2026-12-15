// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.io.IOException;

/**
 * Counters and verified appliance identity from one read.
 *
 * @param device the local member and running software
 * @param timing event rows and optional warning
 */
public record TimingSample(Device device, RuleTiming timing) {
    /**
     * The peer verified before and after the stats read.
     *
     * @param member local appliance member
     * @param version running software version
     * @param build running software build
     */
    public record Device(String member, String version, String build) {}

    /** Classified timing read failures. */
    public enum Failure {
        /** The driver could not complete the read. */
        DRIVER_ERROR,
        /** The role lacks permission to read the statistics. */
        DENIED,
        /** The appliance could not authenticate the request. */
        UNAUTHENTICATED,
        /** The appliance identity changed before or after the read. */
        WRONG_DEVICE
    }

    /** An appliance or driver failure while sampling timing. */
    public static final class ReadException extends IOException {
        /** Cause retained when this exception is serialised. */
        private final Failure failure;

        ReadException(Failure failure, String message) {
            super(message);
            this.failure = failure;
        }

        /**
         * Gets the classified cause of the failed read.
         * @return the failure category
         */
        public Failure failure() { return failure; }
    }
}
