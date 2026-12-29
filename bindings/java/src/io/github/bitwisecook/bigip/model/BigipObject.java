// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.FieldState;
import io.github.bitwisecook.bigip.adaptor.Observation;
import io.github.bitwisecook.bigip.adaptor.View;

/**
 * An object of any kind that a view has. Use a pattern to get the class of its kind:
 *
 * <pre>{@code
 * switch (profile) {
 *     case ProfileClientSsl ssl -> ...
 *     case ProfileHttp http -> ...
 *     default -> ...
 * }
 * }</pre>
 */
public interface BigipObject extends Target {
    /** {@return the kind, such as {@code ltm/pool}} */
    String kind();

    /** {@return what a program can do with the kind} */
    Access access();

    /** {@return the full name, such as {@code /Common/web}} */
    String name();

    /** {@return the view that has the object} */
    View view();

    /** {@return the observation that the object reads. It never changes} */
    Observation observation();

    /** {@return the object that has this one as a part, or empty} */
    Optional<BigipObject> parent();

    /** {@return each object of the view that has a link to this one} */
    Users usedBy();

    /**
     * Returns the state of a field.
     *
     * @param field catalogue name, such as {@code default-pool}
     * @return the state, or {@link FieldState#UNREAD} if the source did not give the field
     */
    FieldState fieldState(String field);
}
