// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.document;

import java.util.List;
import java.util.Map;
import java.util.Optional;

/**
 * What does not follow the types. It never has a value of the document.
 *
 * @param level whether it is an error
 * @param path JSON pointer of the value, with {@code *} in the place of a name that is a secret
 * @param rule such as {@code type}, {@code unknown_property}, {@code missing} or {@code limit}
 * @param text the finding as a sentence
 * @param property the property, for the rules {@code missing} and {@code unknown_class}
 * @param expected the types that the value can have, for the rule {@code type}
 */
public record Finding(Level level, String path, String rule, String text, Optional<String> property,
                      List<String> expected) {
    /** Whether a finding is an error. */
    public enum Level {
        /** A wrong type. */ ERROR,
        /** It can be correct for another version of the engine. */ WARNING
    }

    /** Keeps an immutable copy of the types. */
    public Finding { expected = List.copyOf(expected); }

    static Finding of(Map<?, ?> fields) {
        return new Finding("error".equals(fields.get("level")) ? Level.ERROR : Level.WARNING,
            (String) fields.get("path"), (String) fields.get("rule"), (String) fields.get("text"),
            Optional.ofNullable((String) fields.get("property")), Source.texts(fields.get("expected")));
    }

    /** {@return the finding as a sentence} */
    @Override public String toString() { return text; }
}
