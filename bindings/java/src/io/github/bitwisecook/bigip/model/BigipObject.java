// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

import io.github.bitwisecook.bigip.adaptor.FieldState;
import io.github.bitwisecook.bigip.adaptor.Key;
import io.github.bitwisecook.bigip.adaptor.Observation;

/**
 * An object of one kind, read from an observation of a view. Each generated class, such as
 * {@link io.github.bitwisecook.bigip.model.ltm.Pool}, implements it. Select by kind with a
 * {@code switch}, which must have a default case, because kinds are open:
 *
 * <pre>{@code
 * switch (object) {
 *     case Pool pool -> use(pool.loadBalancingMode());
 *     default -> skip(object.kind());
 * }
 * }</pre>
 *
 * <p>Two objects are equal when they have the same class and the same key.
 */
public interface BigipObject {
    /** {@return the kind, such as {@code ltm/pool}} */
    String kind();

    /** {@return what a program can do with the kind} */
    Access access();

    /** {@return the key} */
    Key key();

    /** {@return the full name, such as {@code /Common/web}} */
    String name();

    /** {@return the observation that the object reads. It never changes} */
    Observation observation();

    /**
     * Returns the state of a field.
     *
     * @param field catalogue name, such as {@code default-pool}
     * @return the state, or {@link FieldState#UNREAD} if the source did not give the field
     */
    FieldState fieldState(String field);
}
