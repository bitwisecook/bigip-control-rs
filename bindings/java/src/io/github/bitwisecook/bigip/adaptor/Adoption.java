// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Arrays;
import java.util.List;
import java.util.Objects;
import java.util.Optional;

/**
 * What an adoption records: the owner, the managed fields, the actor and the approval. With
 * {@code expected}, each object must be as that view read it.
 *
 * <pre>{@code
 * device.adopt(List.of(pool), Adoption.of("shop", "ops", "CHG-1").managed("members").expected(review))
 * }</pre>
 *
 * @param owner owner, such as an application
 * @param managed fields that the owner manages. Empty for the full object
 * @param actor who adopts
 * @param approval approval, such as a change ticket
 * @param expected view of the review, from a load, or empty
 */
public record Adoption(String owner, List<String> managed, String actor, String approval, Optional<View> expected) {
    /** Keeps an immutable copy, and makes sure that no field is null. */
    public Adoption {
        Objects.requireNonNull(owner, "owner");
        managed = List.copyOf(managed);
        Objects.requireNonNull(actor, "actor");
        Objects.requireNonNull(approval, "approval");
        Objects.requireNonNull(expected, "expected");
    }

    /**
     * Adopts the full object, with no comparison.
     *
     * @param owner owner, such as an application
     * @param actor who adopts
     * @param approval approval, such as a change ticket
     * @return the adoption
     */
    public static Adoption of(String owner, String actor, String approval) {
        return new Adoption(owner, List.of(), actor, approval, Optional.empty());
    }

    /**
     * Manages only these fields.
     *
     * @param fields catalogue names of the fields
     * @return a new adoption
     */
    public Adoption managed(String... fields) {
        return new Adoption(owner, Arrays.asList(fields), actor, approval, expected);
    }

    /**
     * Compares each object with the view of the review. A change since that view gives
     * {@code bigip.adopt.changed}.
     *
     * @param view view from a load
     * @return a new adoption
     */
    public Adoption expected(View view) {
        return new Adoption(owner, managed, actor, approval, Optional.of(view));
    }
}
