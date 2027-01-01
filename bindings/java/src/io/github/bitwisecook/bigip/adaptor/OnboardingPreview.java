// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.Json;

/**
 * The scope of a deployment of Declarative Onboarding (DO). It has names and no values.
 *
 * @param requested the entries of the declaration
 * @param previous the last declaration that the device deployed
 * @param observed what DO reads from the device
 * @param knownClasses the classes of the declaration and of the last one
 * @param possibleRestores the entries that only the last declaration has, or empty if they are not known
 * @param sideEffects the changes that the deployment can make outside the declaration
 * @param sideEffectsKnown false if {@code sideEffects} has only the classes that the declaration names
 * @param unknownVariables the database variables that the device does not have. A deployment refuses them
 * @param wrongVariables the reason for each database variable with a value that the device does not permit. A
 *     deployment refuses them
 */
public record OnboardingPreview(List<Entry> requested, History previous, Inspection observed, List<String> knownClasses,
                                Optional<List<Entry>> possibleRestores, List<SideEffect> sideEffects,
                                boolean sideEffectsKnown, List<String> unknownVariables,
                                Map<String, String> wrongVariables) {
    /** Makes sure that no field is null, and copies the collections. */
    public OnboardingPreview {
        Objects.requireNonNull(previous, "previous");
        Objects.requireNonNull(observed, "observed");
        requested = List.copyOf(requested);
        knownClasses = List.copyOf(knownClasses);
        possibleRestores = possibleRestores.map(List::copyOf);
        sideEffects = List.copyOf(sideEffects);
        unknownVariables = List.copyOf(unknownVariables);
        wrongVariables = Map.copyOf(wrongVariables);
    }

    /**
     * An entry of a declaration.
     *
     * @param className the DO class
     * @param name the name, or empty for the tenant itself
     * @param properties the names of its properties
     */
    public record Entry(String className, Optional<String> name, List<String> properties) {
        /** Makes sure that no field is null, and copies the list. */
        public Entry {
            Objects.requireNonNull(className, "className");
            Objects.requireNonNull(name, "name");
            properties = List.copyOf(properties);
        }
    }

    /** The last declaration that the device deployed. */
    public sealed interface History {
        /** The device has no deployment. */
        record Empty() implements History {}

        /**
         * The device has a deployment.
         *
         * @param entries the entries of its declaration
         */
        record Applied(List<Entry> entries) implements History {
            /** Copies the list. */
            public Applied { entries = List.copyOf(entries); }
        }

        /** The reply does not establish which declaration was last. */
        record Unknown() implements History {}
    }

    /** What DO reads from the device. */
    public sealed interface Inspection {
        /**
         * DO read the device.
         *
         * @param entries the entries on the device
         */
        record Inspected(List<Entry> entries) implements Inspection {
            /** Copies the list. */
            public Inspected { entries = List.copyOf(entries); }
        }

        /**
         * DO refused to read the device.
         *
         * @param code the code of the result
         * @param reasons the reasons
         */
        record Refused(int code, List<String> reasons) implements Inspection {
            /** Copies the list. */
            public Refused { reasons = List.copyOf(reasons); }
        }

        /** A state that this version does not know. */
        record Unknown() implements Inspection {}
    }

    /** A change that a deployment can make outside the declaration. */
    public sealed interface SideEffect {
        /** {@return the effect as a sentence} */
        String text();

        /**
         * The deployment removes an entry.
         *
         * @param className the DO class
         * @param name the name
         * @param text the effect as a sentence
         */
        record Remove(String className, String name, String text) implements SideEffect {}

        /**
         * The deployment can remove an entry.
         *
         * @param className the DO class
         * @param name the name
         * @param text the effect as a sentence
         */
        record MayRemove(String className, String name, String text) implements SideEffect {}

        /**
         * The deployment makes an entry.
         *
         * @param className the DO class
         * @param name the name
         * @param text the effect as a sentence
         */
        record Create(String className, String name, String text) implements SideEffect {}

        /**
         * The deployment removes SNMP communities.
         *
         * @param count how many
         * @param text the effect as a sentence
         */
        record RemoveCommunities(long count, String text) implements SideEffect {}

        /**
         * The deployment makes SNMP communities.
         *
         * @param count how many
         * @param text the effect as a sentence
         */
        record CreateCommunities(long count, String text) implements SideEffect {}

        /**
         * The device and the declaration have different SNMP communities.
         *
         * @param device how many the device has
         * @param document how many the declaration has
         * @param text the effect as a sentence
         */
        record OtherCommunities(long device, long document, String text) implements SideEffect {}

        /**
         * The deployment changes the provisioning level of a module.
         *
         * @param module the module
         * @param from the level on the device
         * @param to the level in the declaration
         * @param text the effect as a sentence
         */
        record Module(String module, String from, String to, String text) implements SideEffect {}

        /**
         * An effect that this version does not know.
         *
         * @param kind the word for the effect
         * @param text the effect as a sentence
         */
        record Unrecognised(String kind, String text) implements SideEffect {}
    }

    static OnboardingPreview read(String json) {
        var fields = (Map<?, ?>) Json.read(json);
        var wrong = new HashMap<String, String>();
        ((Map<?, ?>) fields.get("wrong_variables")).forEach((name, reason) -> wrong.put((String) name, (String) reason));
        var restores = fields.get("possible_restores");
        return new OnboardingPreview(entries(fields.get("requested")), history((Map<?, ?>) fields.get("previous")),
            inspection((Map<?, ?>) fields.get("observed")), texts(fields.get("known_classes")),
            restores == null ? Optional.empty() : Optional.of(entries(restores)),
            ((List<?>) fields.get("side_effects")).stream().map(tree -> effect((Map<?, ?>) tree)).toList(),
            (Boolean) fields.get("side_effects_known"), texts(fields.get("unknown_variables")), wrong);
    }

    private static List<Entry> entries(Object tree) {
        return ((List<?>) tree).stream().map(one -> {
            var fields = (Map<?, ?>) one;
            return new Entry((String) fields.get("class"), Optional.ofNullable((String) fields.get("name")),
                texts(fields.get("properties")));
        }).toList();
    }

    static List<String> texts(Object tree) {
        return ((List<?>) tree).stream().map(String.class::cast).toList();
    }

    private static History history(Map<?, ?> fields) {
        return switch ((String) fields.get("state")) {
            case "empty" -> new History.Empty();
            case "applied" -> new History.Applied(entries(fields.get("entries")));
            default -> new History.Unknown();
        };
    }

    private static Inspection inspection(Map<?, ?> fields) {
        return switch ((String) fields.get("state")) {
            case "inspected" -> new Inspection.Inspected(entries(fields.get("entries")));
            case "refused" -> new Inspection.Refused(((Number) fields.get("code")).intValue(), texts(fields.get("reasons")));
            default -> new Inspection.Unknown();
        };
    }

    private static SideEffect effect(Map<?, ?> fields) {
        var kind = (String) fields.get("kind");
        var text = (String) fields.get("text");
        var className = (String) fields.get("class");
        var name = (String) fields.get("name");
        return switch (kind) {
            case "remove" -> new SideEffect.Remove(className, name, text);
            case "may-remove" -> new SideEffect.MayRemove(className, name, text);
            case "create" -> new SideEffect.Create(className, name, text);
            case "remove-communities" -> new SideEffect.RemoveCommunities((Long) fields.get("count"), text);
            case "create-communities" -> new SideEffect.CreateCommunities((Long) fields.get("count"), text);
            case "other-communities" ->
                new SideEffect.OtherCommunities((Long) fields.get("device"), (Long) fields.get("document"), text);
            case "module" -> new SideEffect.Module((String) fields.get("module"), (String) fields.get("from"),
                (String) fields.get("to"), text);
            default -> new SideEffect.Unrecognised(kind, text);
        };
    }
}
