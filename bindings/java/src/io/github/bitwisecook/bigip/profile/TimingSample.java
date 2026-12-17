// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.profile;

import java.io.IOException;

/**
 * Timing counters and the device that they came from.
 *
 * @param device device that reported the counters
 * @param timing counters of the iRule
 */
public record TimingSample(Device device, RuleTiming timing) {
    /**
     * Identity of a device and its software.
     *
     * @param member identity of the device, which a manifest uses for the writer
     * @param version software version
     * @param build software build
     */
    public record Device(String member, String version, String build) {}

    /** Cause of a failed timing read. */
    public enum Failure {
        /** The driver did not complete the read. */
        DRIVER_ERROR,
        /** The account does not have permission to read the statistics. */
        DENIED,
        /** The password of the account has expired. */
        UNAUTHENTICATED,
        /** The device changed during the read. */
        WRONG_DEVICE
    }

    /** Failed timing read. */
    public static final class ReadException extends IOException {
        /** Cause of the failure. */
        private final Failure failure;

        ReadException(Failure failure, String message) {
            super(message);
            this.failure = failure;
        }

        /**
         * Returns the cause of the failure.
         * @return the cause
         */
        public Failure failure() { return failure; }
    }
}
