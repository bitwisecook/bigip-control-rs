// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Map;
import java.util.Objects;
import io.github.bitwisecook.bigip.model.Word;

/**
 * One object that a request to AS3 makes, changes or deletes. It has no value.
 *
 * @param effectText the effect as the library writes it, such as {@code create}
 * @param key the object
 * @param properties the properties that change, with their names in tmsh
 * @param onlySecrets true when only secrets differ. AS3 encrypts a secret again for each request, so
 *     the secret can be the same one
 */
public record TenantChange(String effectText, Key key, List<String> properties, boolean onlySecrets) {
    /** Makes sure that no field is null, and copies the list. */
    public TenantChange {
        Objects.requireNonNull(effectText, "effectText");
        Objects.requireNonNull(key, "key");
        properties = List.copyOf(properties);
    }

    /** {@return what the request does with the object} */
    public Effect effect() { return TenantReview.word(Effect.values(), effectText, Effect.UNRECOGNISED); }

    static TenantChange of(Object tree) {
        var fields = (Map<?, ?>) tree;
        return new TenantChange((String) fields.get("effect"),
            new Key((String) fields.get("kind"), (String) fields.get("path")),
            ((List<?>) fields.get("properties")).stream().map(String.class::cast).toList(),
            (Boolean) fields.get("only_secrets"));
    }

    /** What a request does with an object. */
    public enum Effect implements Word {
        /** The request makes the object. */
        CREATE("create"),
        /** The request changes the object. */
        CHANGE("change"),
        /** The request deletes the object. */
        DELETE("delete"),
        /** A word that this version does not know. {@link TenantChange#effectText} has its text. */
        UNRECOGNISED("");

        private final String text;

        Effect(String text) { this.text = text; }

        @Override
        public String text() { return text; }
    }
}
