// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.Json;
import io.github.bitwisecook.bigip.model.Word;

/**
 * A temporary file that an AS3 deployment made.
 *
 * @param path the full path on the device
 * @param stateText the state as the library writes it, such as {@code removed}
 * @param reasonText why the file stays, as the library writes it, or empty
 */
public record TemporaryFile(String path, String stateText, Optional<String> reasonText) {
    /** Makes sure that no field is null. */
    public TemporaryFile {
        Objects.requireNonNull(path, "path");
        Objects.requireNonNull(stateText, "stateText");
        Objects.requireNonNull(reasonText, "reasonText");
    }

    /** {@return what happened to the file} */
    public State state() { return TenantReview.word(State.values(), stateText, State.UNRECOGNISED); }

    /** {@return why the file stays, or empty for a file that was removed} */
    public Optional<Reason> reason() {
        return reasonText.map(text -> TenantReview.word(Reason.values(), text, Reason.UNRECOGNISED));
    }

    static List<TemporaryFile> read(String json) {
        return ((List<?>) Json.read(json)).stream().map(tree -> {
            var fields = (Map<?, ?>) tree;
            return new TemporaryFile((String) fields.get("path"), (String) fields.get("state"),
                Optional.ofNullable((String) fields.get("reason")));
        }).toList();
    }

    /** What happened to a temporary file. */
    public enum State implements Word {
        /** The library removed the file. */
        REMOVED("removed"),
        /** The file is on the device. */
        LEFT("left"),
        /** A word that this version does not know. {@link TemporaryFile#stateText} has its text. */
        UNRECOGNISED("");

        private final String text;

        State(String text) { this.text = text; }

        @Override
        public String text() { return text; }
    }

    /** Why a temporary file stays on the device. */
    public enum Reason implements Word {
        /** The file was on the device before the deployment. */
        WAS_THERE_BEFORE("was-there-before"),
        /** Another request to AS3 ran at the same time. */
        OTHER_REQUEST("other-request"),
        /** The name of the file does not have the tenant. */
        NO_TENANT_IN_NAME("no-tenant-in-name"),
        /** The result of the deployment is not known. */
        IN_DOUBT("in-doubt"),
        /** The account cannot remove files. */
        NO_ACCESS("no-access"),
        /** The removal failed. */
        FAILED("failed"),
        /** A word that this version does not know. {@link TemporaryFile#reasonText} has its text. */
        UNRECOGNISED("");

        private final String text;

        Reason(String text) { this.text = text; }

        @Override
        public String text() { return text; }
    }
}
