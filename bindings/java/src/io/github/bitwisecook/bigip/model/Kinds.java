// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import io.github.bitwisecook.bigip.adaptor.Observation;
import io.github.bitwisecook.bigip.adaptor.View;

/** The kind of each generated class, and the class of each kind. */
public final class Kinds {
    private record Type(String kind, MethodHandle constructor) {}

    private static final ClassValue<Type> TYPES = new ClassValue<>() {
        @Override
        protected Type computeValue(Class<?> type) {
            try {
                var constructor = MethodHandles.publicLookup()
                    .findConstructor(type, MethodType.methodType(void.class, View.class, Observation.class));
                return new Type((String) type.getField("KIND").get(null),
                    constructor.asType(MethodType.methodType(TypedObject.class, View.class, Observation.class)));
            } catch (ReflectiveOperationException failed) {
                throw new IllegalArgumentException(type.getName() + " is not a class of one kind", failed);
            }
        }
    };

    private Kinds() {}

    /**
     * Returns the kind of a class.
     *
     * @param type generated class, such as {@code Pool.class}
     * @return the kind, such as {@code ltm/pool}
     * @throws IllegalArgumentException if the class is not for one kind
     */
    public static String of(Class<? extends TypedObject> type) { return TYPES.get(type).kind(); }

    /**
     * Reads an observation with the class of its kind.
     *
     * @param view view of the observation
     * @param observation observation
     * @return the object. It is an {@link OtherObject} for a kind that this version has no class for
     */
    public static TypedObject read(View view, Observation observation) {
        var name = Catalogue.CLASSES.get(observation.key().kind());
        if (name == null) return new OtherObject(view, observation);
        try {
            return read(Class.forName(name).asSubclass(TypedObject.class), view, observation);
        } catch (ClassNotFoundException missing) {
            return new OtherObject(view, observation);
        }
    }

    /**
     * Reads an observation with a class.
     *
     * @param <T> the class
     * @param type class of the kind of the observation
     * @param view view of the observation
     * @param observation observation
     * @return the object
     */
    public static <T extends TypedObject> T read(Class<T> type, View view, Observation observation) {
        try {
            return type.cast((TypedObject) TYPES.get(type).constructor().invokeExact(view, observation));
        } catch (RuntimeException | Error failed) {
            throw failed;
        } catch (Throwable failed) {
            throw new IllegalStateException(failed);
        }
    }
}
