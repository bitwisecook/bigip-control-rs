// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;
import java.util.OptionalLong;

/** A class established by an object's observed marker, or unknown when evidence is insufficient. */
public sealed interface ObjectClassification permits ObjectClassification.Known, ObjectClassification.Unknown {
    /** Classes that require a positive marker observation. */
    enum Kind {
        /** The marker identifies a system object. */
        SYSTEM,
        /** The marker identifies an object outside the system set. */
        USER
    }

    /**
     * The classification and the provenance of its marker.
     *
     * @param kind class established by the marker
     * @param field catalogue name of the marker field
     * @param source driver that supplied the marker
     * @param revision unsigned revision, if supplied. Use {@link Long#toUnsignedString(long)} to display it.
     */
    record Known(Kind kind, String field, String source, OptionalLong revision) implements ObjectClassification {
        /** Creates classification evidence with a field and its source. */
        public Known {
            Objects.requireNonNull(kind, "kind");
            Objects.requireNonNull(field, "field");
            Objects.requireNonNull(source, "source");
            Objects.requireNonNull(revision, "revision");
        }
    }

    /** Evidence does not establish a class. */
    enum Unknown implements ObjectClassification {
        /** There is no positive marker evidence. */
        INSTANCE
    }
}
