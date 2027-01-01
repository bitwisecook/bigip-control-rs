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
 * What a declaration of Declarative Onboarding (DO) does to the native fields of a device. It has no secret value.
 *
 * @param fields the native fields that the declaration sets
 * @param unmapped the properties that the library knows no native field for
 */
public record OnboardingChanges(List<FieldChange> fields, List<Unmapped> unmapped) {
    /** Copies the lists. */
    public OnboardingChanges {
        fields = List.copyOf(fields);
        unmapped = List.copyOf(unmapped);
    }

    /**
     * A native field that the declaration sets.
     *
     * @param paths the JSON pointers of the properties that set the field. Empty for an entry that only the device has
     * @param key the object, or empty if the declaration does not name it
     * @param field the name of the field
     * @param effectText the word for the effect
     * @param reason why the effect is unclear, or empty
     * @param now the field on the device, or empty if there is none, and for a secret
     * @param after the field in the declaration, or empty if there is none, and for a secret
     */
    public record FieldChange(List<String> paths, Optional<Key> key, String field, String effectText,
                              Optional<String> reason, Optional<Field> now, Optional<Field> after) {
        /** Makes sure that no field is null, and copies the list. */
        public FieldChange {
            paths = List.copyOf(paths);
            Objects.requireNonNull(key, "key");
            Objects.requireNonNull(field, "field");
            Objects.requireNonNull(effectText, "effectText");
            Objects.requireNonNull(reason, "reason");
            Objects.requireNonNull(now, "now");
            Objects.requireNonNull(after, "after");
        }

        /** {@return what the declaration does to the field} */
        public Effect effect() { return TenantReview.word(Effect.values(), effectText, Effect.UNRECOGNISED); }
    }

    /**
     * A property that the library knows no native field for.
     *
     * @param className the DO class
     * @param path the JSON pointer of the property
     */
    public record Unmapped(String className, String path) {
        /** Makes sure that no field is null. */
        public Unmapped {
            Objects.requireNonNull(className, "className");
            Objects.requireNonNull(path, "path");
        }
    }

    /** What a declaration does to a field. */
    public enum Effect implements Word {
        /** The device has the value already. */
        SAME("same"),
        /** The declaration changes the value. */
        CHANGE("change"),
        /** The device does not have the object or the entry. */
        CREATE("create"),
        /** Only the device has this entry. */
        EXTRA("extra"),
        /** The value is a secret, so nothing compares it. */
        SECRET("secret"),
        /** The library cannot tell. {@link FieldChange#reason} has the cause. */
        UNCLEAR("unclear"),
        /** A word that this version does not know. {@link FieldChange#effectText} has its text. */
        UNRECOGNISED("");

        private final String text;

        Effect(String text) { this.text = text; }

        @Override
        public String text() { return text; }
    }

    static OnboardingChanges read(String json) {
        var report = (Map<?, ?>) Json.read(json);
        return new OnboardingChanges(
            ((List<?>) report.get("fields")).stream().map(tree -> change((Map<?, ?>) tree)).toList(),
            ((List<?>) report.get("unmapped")).stream().map(tree -> (Map<?, ?>) tree)
                .map(one -> new Unmapped((String) one.get("class"), (String) one.get("path"))).toList());
    }

    private static FieldChange change(Map<?, ?> tree) {
        var name = (String) tree.get("field");
        return new FieldChange(OnboardingPreview.texts(tree.get("paths")),
            Optional.ofNullable((Map<?, ?>) tree.get("key")).map(OnboardingChanges::key), name,
            (String) tree.get("effect"), Optional.ofNullable((String) tree.get("reason")),
            field(name, (Map<?, ?>) tree.get("now")), field(name, (Map<?, ?>) tree.get("after")));
    }

    private static Key key(Map<?, ?> tree) {
        return new Key((String) tree.get("kind"), (String) tree.get("name"),
            Optional.ofNullable((Map<?, ?>) tree.get("parent")).map(OnboardingChanges::key));
    }

    private static Optional<Field> field(String name, Map<?, ?> tree) {
        if (tree == null) return Optional.empty();
        var value = tree.get("value");
        return Optional.of(switch ((String) tree.get("state")) {
            case "known" -> new Field(name, FieldState.KNOWN, Optional.of(value(value)));
            case "null" -> new Field(name, FieldState.NULL, Optional.empty());
            case "unset" -> new Field(name, FieldState.UNSET, Optional.empty());
            case "opaque" -> new Field(name, FieldState.OPAQUE,
                Optional.of(Value.of(value instanceof String text ? text : Json.write(value))));
            default -> new Field(name, FieldState.UNREAD, Optional.empty());
        });
    }

    private static Value value(Object value) {
        return switch (value) {
            case Boolean flag -> Value.of(flag);
            case Long number -> Value.of(number);
            case String text -> Value.of(text);
            case List<?> items -> Value.list(items.stream().map(OnboardingChanges::value).toList());
            case null, default -> Value.of(Json.write(value));
        };
    }
}
