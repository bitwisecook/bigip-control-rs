// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Map;
import java.util.Optional;
import io.github.bitwisecook.bigip.Json;

/**
 * The outcome of one participant after the estate switch.
 *
 * @param name participant authority
 * @param run SDK run ID for the participant
 * @param committed whether that run committed
 * @param attempt attempt identifier, if recorded
 */
public record EstateStageOutcome(String name, String run, boolean committed, Optional<String> attempt) {
    static List<EstateStageOutcome> decodeMany(String text) {
        return ((List<?>) Json.read(text)).stream().map(field -> {
            var entry = (Map<?, ?>) field;
            return new EstateStageOutcome((String) entry.get("name"), (String) entry.get("run"),
                (Boolean) entry.get("committed"), Optional.ofNullable((String) entry.get("attempt")));
        }).toList();
    }
}
