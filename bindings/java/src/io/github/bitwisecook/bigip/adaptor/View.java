// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.time.Instant;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.Set;
import java.util.stream.Stream;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.NotFoundException;
import io.github.bitwisecook.bigip.model.BigipObject;
import io.github.bitwisecook.bigip.model.Kinds;
import io.github.bitwisecook.bigip.model.TypedObject;

/**
 * A loaded view. It never changes, access does no I/O, and more than one thread can use it. A view
 * from a load also keeps the native view for {@link Adoption#expected(View)} and
 * {@link Device#statistics(View, String)}. Two views with the same values are equal, also
 * if their times are different.
 */
public final class View {
    private final String authority;
    private final Map<Key, Observation> objects;
    private final List<SourceDifference> differences;
    private final Optional<Instant> readAt;
    /** The native view of a load, or null. */
    final NativeMemory handle;

    /**
     * Makes a view with no native view. Adoption and statistics require a view from a load.
     *
     * @param authority authority of the device
     * @param objects each object by key, in key order
     * @param differences each field that two drivers of the device give with different values, in
     *     key order, the parts after their object
     */
    public View(String authority, Map<Key, Observation> objects, List<SourceDifference> differences) {
        this(authority, objects, differences, Optional.empty(), 0);
    }

    View(String authority, Map<Key, Observation> objects, List<SourceDifference> differences,
         Optional<Instant> readAt, long pointer) {
        this.authority = Objects.requireNonNull(authority, "authority");
        this.objects = Collections.unmodifiableMap(new LinkedHashMap<>(objects));
        this.differences = List.copyOf(differences);
        this.readAt = readAt;
        handle = pointer == 0 ? null : new NativeMemory("view", pointer, Native::viewFree);
        if (handle != null) NativeMemory.own(this, handle);
    }

    /** {@return the authority of the device} */
    public String authority() { return authority; }

    /**
     * {@return the time of the oldest answer in the view, or empty for an archive or a view that the
     * program made. Without a kept answer, it is the time of the load}
     */
    public Optional<Instant> readAt() { return readAt; }

    /** {@return the facts of each object by key, in key order} */
    public Map<Key, Observation> observations() { return objects; }

    /**
     * {@return each field that two drivers of the device give with different values, in key order,
     * the parts after their object}
     */
    public List<SourceDifference> differences() { return differences; }

    /**
     * Returns the facts of a key, also of a part.
     *
     * @param key key
     * @return the facts, or empty if the view does not have them
     */
    public Optional<Observation> observation(Key key) {
        if (key.parent().isEmpty()) return Optional.ofNullable(objects.get(key));
        return observation(key.parent().get()).flatMap(owner -> Stream.concat(
                owner.parts().values().stream(), owner.blocks().values().stream().flatMap(List::stream))
            .filter(part -> part.key().equals(key)).findFirst());
    }

    private Optional<Observation> present(Key key) {
        var found = observation(key).filter(facts -> facts.presence() != Presence.ABSENT);
        if (found.isEmpty()) links().requireObject(key);
        return found;
    }

    private NotFoundException missing(Key key) {
        return NotFoundException.of("bigip.view.not-found", authority + " has no " + key, key.toString());
    }

    /**
     * Returns an object.
     *
     * @param <T> the class
     * @param type class of the object, such as {@code Virtual.class}
     * @param name full name, such as {@code /Shop/checkout}
     * @return the object
     * @throws NotFoundException if the device does not have it
     * @throws io.github.bitwisecook.bigip.errors.NotLoadedException if the load did not read it
     */
    public <T extends TypedObject> T get(Class<T> type, String name) {
        return find(type, name).orElseThrow(() -> missing(new Key(Kinds.of(type), name)));
    }

    /**
     * Returns the only object of a kind that has no name, such as {@code Httpd.class}.
     *
     * @param <T> the class
     * @param type class of the object
     * @return the object
     * @throws io.github.bitwisecook.bigip.errors.NotLoadedException if the load did not read it
     */
    public <T extends TypedObject> T get(Class<T> type) { return get(type, ""); }

    /**
     * Returns an object, or empty if the device does not have it.
     *
     * @param <T> the class
     * @param type class of the object
     * @param name full name
     * @return the object
     * @throws io.github.bitwisecook.bigip.errors.NotLoadedException if the load did not read it, so
     *     the view cannot tell
     */
    public <T extends TypedObject> Optional<T> find(Class<T> type, String name) {
        return present(new Key(Kinds.of(type), name)).map(facts -> Kinds.read(type, this, facts));
    }

    /**
     * Returns the object of a key. Its class is the class of its kind.
     *
     * @param key key of an object, or of a part
     * @return the object
     * @throws NotFoundException if the device does not have it
     * @throws io.github.bitwisecook.bigip.errors.NotLoadedException if the load did not read it
     */
    public BigipObject object(Key key) { return Kinds.read(this, present(key).orElseThrow(() -> missing(key))); }

    /**
     * Returns every object of a class, in key order.
     *
     * @param <T> the class
     * @param type class of the objects, such as {@code Virtual.class}
     * @return the objects. The list is empty only if the device has none
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the load did not read the kind, or
     *     the device refused it
     */
    public <T extends TypedObject> List<T> all(Class<T> type) {
        var kind = Kinds.of(type);
        links().requireKind(kind);
        return objects.values().stream()
            .filter(facts -> facts.key().kind().equals(kind) && facts.presence() != Presence.ABSENT)
            .map(facts -> Kinds.read(type, this, facts)).toList();
    }

    /** {@return the links by the names of the catalogue} */
    public ViewLinks links() { return new ViewLinks(this); }

    /** {@return the error of each kind that the device refused, for a load with {@code partial}} */
    public Map<String, BigipException> refused() { return links().refused(); }

    /**
     * Projects configured certificate file expiry from this view without I/O.
     * Load the certificate file kind to obtain inventory coverage.
     *
     * @return owned file evidence with authority, coverage and source refusal
     * @throws IllegalStateException if this view has no native observations
     */
    public CertificateExpiryInventory certificateExpiryInventory() {
        if (handle == null) throw new IllegalStateException("The view is not from a load");
        return CertificateExpiryInventory.decode(handle.use(Native::viewCertificateExpiry));
    }

    /**
     * Projects readable certificates and unread files from the native view without I/O.
     *
     * @return owned certificate details
     * @throws IllegalStateException if this view is not from a load
     */
    public CertificateFindings certificateFindings() {
        if (handle == null) throw new IllegalStateException("The view is not from a load");
        return CertificateFindings.decode(handle.use(Native::viewCertificateFindings));
    }

    /**
     * Resolves client and server SSL profiles from the native view without I/O.
     * Include both profile kinds, their parents and any custom cipher group rules.
     *
     * @return owned profile settings
     * @throws IllegalStateException if this view is not from a load
     */
    public List<SslProfileFinding> sslProfileFindings() {
        if (handle == null) throw new IllegalStateException("The view is not from a load");
        return SslProfileFinding.decode(handle.use(Native::viewSslProfileFindings));
    }

    /** {@return the keys, in key order} */
    public Set<Key> keys() { return objects.keySet(); }

    /** {@return the number of objects} */
    public int size() { return objects.size(); }

    @Override
    public boolean equals(Object other) {
        return other instanceof View view && authority.equals(view.authority) && objects.equals(view.objects)
            && differences.equals(view.differences);
    }

    @Override
    public int hashCode() { return Objects.hash(authority, objects, differences); }

    @Override
    public String toString() {
        return "View[authority=" + authority + ", objects=" + objects + ", differences=" + differences + "]";
    }
}
