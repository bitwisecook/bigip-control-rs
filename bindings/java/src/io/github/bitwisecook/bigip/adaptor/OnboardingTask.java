// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Optional;
import java.util.OptionalInt;

/**
 * One observation of the device's Declarative Onboarding (DO) task.
 *
 * @param id UUID of the DO task on this device
 * @param state state reported by DO
 * @param resultCode result code, if reported
 * @param rolledBack whether DO reported a rollback
 * @param messageId message identifier, if reported
 */
public record OnboardingTask(String id, State state, OptionalInt resultCode, boolean rolledBack,
                             Optional<String> messageId) {
    /** States of the DO task. */
    public enum State {
        /** DO reports that the task is still running. */ RUNNING,
        /** DO reports that the task succeeded. */ SUCCEEDED,
        /** DO reports that the task failed. */ FAILED,
        /** The response does not establish a state. */ UNKNOWN;
    }
}
