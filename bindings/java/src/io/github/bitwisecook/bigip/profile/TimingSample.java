// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.profile;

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
}
