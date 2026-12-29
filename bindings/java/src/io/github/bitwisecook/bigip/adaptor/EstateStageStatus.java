// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Map;
import java.util.Optional;
import io.github.bitwisecook.bigip.Json;

/**
 * An observation of a stage's durable journal record.
 *
 * @param id the estate stage ID
 * @param state the stage's journal state
 * @param decided whether the journal holds a commit decision
 * @param participants the authorities and their phases, in stage order
 * @param firstFailure the first refusal or uncertainty recorded by the stage
 */
public record EstateStageStatus(String id, String state, boolean decided, List<Participant> participants,
                                Optional<Failure> firstFailure) {
    /**
     * One participant's journal phase.
     * @param name authority
     * @param phase current phase
     */
    public record Participant(String name, String phase) {}

    /**
     * A recorded stage failure.
     * @param name participant or stage
     * @param code problem code
     * @param message details
     */
    public record Failure(String name, String code, String message) {}

    /** Copies the participant list. */
    public EstateStageStatus { participants = List.copyOf(participants); }

    static EstateStageStatus decode(String text) { return decode((Map<?, ?>) Json.read(text)); }

    static List<EstateStageStatus> decodeMany(String text) {
        return ((List<?>) Json.read(text)).stream().map(item -> decode((Map<?, ?>) item)).toList();
    }

    private static EstateStageStatus decode(Map<?, ?> item) {
        var participants = ((List<?>) item.get("participants")).stream().map(field -> {
            var entry = (Map<?, ?>) field;
            return new Participant((String) entry.get("name"), (String) entry.get("phase"));
        }).toList();
        var failure = Optional.ofNullable((Map<?, ?>) item.get("first_failure")).map(entry ->
            new Failure((String) entry.get("name"), (String) entry.get("code"), (String) entry.get("message")));
        return new EstateStageStatus((String) item.get("id"), (String) item.get("state"),
            (Boolean) item.get("decided"), participants, failure);
    }
}
