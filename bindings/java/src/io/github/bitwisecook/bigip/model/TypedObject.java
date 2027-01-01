// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.math.BigInteger;
import java.time.Instant;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.OptionalLong;
import java.util.Set;
import java.util.function.Function;
import io.github.bitwisecook.bigip.adaptor.Field;
import io.github.bitwisecook.bigip.adaptor.FieldState;
import io.github.bitwisecook.bigip.adaptor.Key;
import io.github.bitwisecook.bigip.adaptor.Observation;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.adaptor.ViewLinks;
import io.github.bitwisecook.bigip.errors.InvalidException;

/**
 * The base of the class of each kind. There is one package for each module of the catalogue, such as
 * {@code io.github.bitwisecook.bigip.model.ltm}:
 *
 * <pre>{@code
 * var server = view.get(Virtual.class, "/Shop/checkout");
 * var pool = server.defaultPool().orElseThrow();   // the object at the end of the link
 * pool.members().get("/Shop/web1:80").ratio();     // OptionalLong
 * }</pre>
 *
 * <p>A getter gives an empty {@code Optional} for a field that is not set on the device. It throws an
 * exception for a value that the view does not have, such as a field that the load did not read, so
 * an unknown value never looks empty. An object does no I/O, and more than one thread can use it.
 */
public abstract class TypedObject implements BigipObject {
    private static final Set<String> TRUE = Set.of("true", "yes", "enabled", "enable", "1");

    private final String kind;
    private final Access access;
    private final View view;
    private final Observation observation;

    /**
     * Reads an observation of one kind.
     *
     * @param kind kind of the class
     * @param access access of the kind
     * @param view view of the observation
     * @param observation observation of an object of that kind
     * @throws IllegalArgumentException if the observation has another kind
     */
    protected TypedObject(String kind, Access access, View view, Observation observation) {
        Objects.requireNonNull(view, "view");
        Objects.requireNonNull(observation, "observation");
        if (!observation.key().kind().equals(kind)) {
            throw new IllegalArgumentException(getClass().getSimpleName() + " reads " + kind + ", not "
                + observation.key().kind());
        }
        this.kind = kind;
        this.access = access;
        this.view = view;
        this.observation = observation;
    }

    @Override public final String kind() { return kind; }

    @Override public final Access access() { return access; }

    @Override public final Key ref() { return observation.key(); }

    @Override public final String name() { return observation.key().name(); }

    @Override public final View view() { return view; }

    @Override public final Observation observation() { return observation; }

    @Override
    public final Optional<BigipObject> parent() { return ref().parent().map(view::object); }

    @Override
    public final Users usedBy() {
        var found = view.links().users(ref());
        return new Users(found.entries().stream().flatMap(entry -> entry.target().stream()
            .map(key -> new Users.User(view.object(key), entry.field()))).toList(), found.complete());
    }

    @Override
    public final FieldState fieldState(String field) {
        return observation.field(field).map(Field::state).orElse(FieldState.UNREAD);
    }

    /** The value of a field, or empty if it is not set, or the error of a field with no value to read. */
    private Optional<Value> value(String id) {
        var found = observation.value(id);
        if (found.isEmpty()) view.links().requireField(ref(), id);
        return found;
    }

    /** Reads the text of a field in another form. */
    private <T> Optional<T> read(String id, Function<String, T> parse) {
        return value(id).map(value -> {
            try {
                return parse.apply(value.toString());
            } catch (IllegalArgumentException wrong) {
                throw InvalidException.of("bigip.view.not-recognised",
                    ref() + " " + id + ": " + value + " does not fit the field");
            }
        });
    }

    /**
     * Reads a field as text.
     *
     * @param id catalogue name
     * @return the text, or empty
     */
    protected final Optional<String> readText(String id) { return value(id).map(Value::toString); }

    /**
     * Reads a field as a whole number.
     *
     * @param id catalogue name
     * @return the number, or empty
     */
    protected final OptionalLong readInteger(String id) {
        return read(id, text -> OptionalLong.of(Long.parseLong(text.strip()))).orElse(OptionalLong.empty());
    }

    /**
     * Reads a whole number, or a word in its place.
     *
     * @param id catalogue name
     * @return the value, or empty
     */
    protected final Optional<NumberOrWord> readNumberOrWord(String id) {
        return value(id).map(value -> NumberOrWord.parse(value.toString()));
    }

    /**
     * Reads a flag, or two words that are on and off.
     *
     * @param id catalogue name
     * @return the flag, or empty
     */
    protected final Optional<Boolean> readFlag(String id) {
        return value(id).map(value -> TRUE.contains(value.toString().toLowerCase(Locale.ROOT)));
    }

    /**
     * Reads a word.
     *
     * @param <W> the words of the field
     * @param id catalogue name
     * @param words each word. The last one is for a word that this version does not know
     * @return the word, or empty
     */
    protected final <W extends Word> Optional<W> readWord(String id, W[] words) {
        return value(id).map(value -> word(value.toString(), words));
    }

    /**
     * Reads a word of an open set.
     *
     * @param <W> the words of the field
     * @param id catalogue name
     * @param words each word that this version knows
     * @return the word, or its text, or empty
     */
    protected final <W extends Word> Optional<ValueOrText<W>> readOpenWord(String id, W[] words) {
        return value(id).map(value -> openWord(value.toString(), words));
    }

    /**
     * Returns the word of a text.
     *
     * @param <W> the words of the field
     * @param text text
     * @param words each word. The last one is for a word that this version does not know
     * @return the word
     */
    protected static <W extends Word> W word(String text, W[] words) {
        for (var word : words) if (word.text().equals(text)) return word;
        return words[words.length - 1];
    }

    /**
     * Returns the word of a text, from an open set.
     *
     * @param <W> the words of the field
     * @param text text
     * @param words each word that this version knows
     * @return the word, or its text
     */
    protected static <W extends Word> ValueOrText<W> openWord(String text, W[] words) {
        for (var word : words) if (word.text().equals(text)) return ValueOrText.of(word);
        return ValueOrText.text(text);
    }

    /**
     * Reads a list. One word is a list with one item.
     *
     * @param <T> the class of an item
     * @param id catalogue name
     * @param item function that reads an item
     * @return the items in order, or empty if the field is not set
     */
    protected final <T> Optional<List<T>> readList(String id, Function<String, T> item) {
        return value(id).map(value -> {
            if (value instanceof Value.Items(var items, var text)) return items.stream().map(Value::toString).map(item).toList();
            var one = value.toString();
            return one.isEmpty() || one.equals("none") ? List.of() : List.of(item.apply(one));
        });
    }

    /**
     * Reads a time, which the device gives in seconds.
     *
     * @param id catalogue name
     * @return the time, or empty
     */
    protected final Optional<Instant> readTime(String id) {
        return read(id, text -> Instant.ofEpochSecond(Long.parseLong(text)));
    }

    /**
     * Reads an address.
     *
     * @param id catalogue name
     * @return the address, or empty
     */
    protected final Optional<Address> readAddress(String id) { return read(id, Address::parse); }

    /**
     * Reads an address and its port, as {@link Endpoint#parse} reads it.
     *
     * @param id catalogue name
     * @return the endpoint, or empty
     */
    protected final Optional<Endpoint> readEndpoint(String id) { return read(id, Endpoint::parse); }

    /**
     * Reads a network.
     *
     * @param id catalogue name
     * @return the network, or empty
     */
    protected final Optional<Network> readNetwork(String id) { return read(id, Network::parse); }

    /**
     * Reads the destination of a monitor.
     *
     * @param id field of the catalogue
     * @return the target, or empty
     */
    protected final Optional<ProbeTarget> readProbeTarget(String id) { return read(id, ProbeTarget::parse); }

    /**
     * Reads the link of a field.
     *
     * @param <T> the class of the target
     * @param id catalogue name
     * @param type class of the target
     * @return the link, or empty
     */
    protected final <T extends BigipObject> Optional<Link<T>> readLink(String id, Class<T> type) {
        return view.links().of(ref(), id, null, null).stream().filter(ViewLinks.Entry::isSet)
            .findFirst().map(entry -> new Link<>(view, entry, type));
    }

    /**
     * Reads a link, or a word in its place.
     *
     * @param <T> the class of the target
     * @param id catalogue name
     * @param type class of the target
     * @return the link or the word, or empty
     */
    protected final <T extends BigipObject> Optional<LinkOrWord<T>> readLinkOrWord(String id, Class<T> type) {
        var link = readLink(id, type);
        if (link.isPresent()) return Optional.of(new LinkOrWord.To<>(link.get()));
        return readText(id).filter(word -> !word.equals("none")).map(LinkOrWord.Text::new);
    }

    /**
     * Reads the links of a field.
     *
     * @param <T> the class of the targets
     * @param id catalogue name
     * @param through link field of each part, or null if the field itself has the links
     * @param type class of the targets
     * @return the objects, in order
     */
    protected final <T extends BigipObject> Links<T> readLinks(String id, String through, Class<T> type) {
        return new Links<>(this, id, through, type);
    }

    /** Reads only links that can point to the selected kind. */
    protected final <T extends BigipObject> Links<T> readLinks(
            String id, String through, Class<T> type, String kind) {
        return new Links<>(this, id, through, type, kind);
    }

    /**
     * Reads a monitor rule.
     *
     * @param id catalogue name
     * @return the rule, or empty
     */
    protected final Optional<MonitorRule> readMonitors(String id) {
        return readText(id).map(text -> new MonitorRule(text, readLinks(id, null, BigipObject.class)));
    }

    /**
     * Reads the parts of a field, such as the members of a pool, or its nested blocks with names.
     *
     * @param <P> the class of the part
     * @param id catalogue name
     * @param type class of the part
     * @return each part by its name, in order
     */
    protected final <P extends TypedObject> Map<String, P> readParts(String id, Class<P> type) {
        var kind = Kinds.of(type);
        view.links().requireParts(ref(), id, kind);
        var found = new LinkedHashMap<String, P>();
        for (var part : observation.parts().values()) {
            if (part.key().kind().equals(kind)) found.put(part.key().name(), Kinds.read(type, view, part));
        }
        for (var block : observation.blocks().getOrDefault(id, List.of())) {
            found.put(block.key().name(), Kinds.read(type, view, block));
        }
        return Collections.unmodifiableMap(found);
    }

    /**
     * Reads the nested blocks of a field.
     *
     * @param <P> the class of the block
     * @param id catalogue name
     * @param type class of the block
     * @return the blocks, in the order of the device
     */
    protected final <P extends TypedObject> List<P> readBlocks(String id, Class<P> type) {
        view.links().requireParts(ref(), id, Kinds.of(type));
        return observation.blocks().getOrDefault(id, List.of()).stream()
            .map(block -> Kinds.read(type, view, block)).toList();
    }

    /**
     * Reads the one nested block of a field.
     *
     * @param <P> the class of the block
     * @param id catalogue name
     * @param type class of the block
     * @return the block, or empty when the field is not set
     */
    protected final <P extends TypedObject> Optional<P> readBlock(String id, Class<P> type) {
        return readBlocks(id, type).stream().findFirst();
    }

    /**
     * Returns whether this certificate and a key are a pair.
     *
     * @param key key
     * @return true if both have the same public key
     */
    protected final boolean isPair(TypedObject key) { return view.links().isPair(ref(), key.view(), key.ref()); }

    /**
     * Reads this database variable in its own type.
     *
     * @param part the value or the default
     * @return the value, or empty for no value
     */
    protected final Optional<VariableValue> readVariable(ViewLinks.VariablePart part) {
        var found = view.links().variable(ref(), part);
        // The numbers of BIGIP_VARIABLE_ in bigip/control.h.
        return found.text().map(text -> switch (found.type()) {
            case 1 -> new VariableValue.Flag(found.flag());
            case 3, 4 -> new VariableValue.Number(new BigInteger(text));
            case 5 -> new VariableValue.Ip(Address.parse(text));
            case 8 -> new VariableValue.OutsideRange(text);
            default -> new VariableValue.Text(text);
        });
    }

    /** {@return the values that the device permits for this database variable} */
    protected final VariableRange readRange() {
        var found = view.links().variable(ref(), ViewLinks.VariablePart.RANGE);
        var types = VariableRange.Type.values();
        var type = found.range() < types.length ? types[found.range()] : VariableRange.Type.OTHER;
        return new VariableRange(type, found.words(), found.min(), found.max(), found.shown());
    }

    /** {@return the endpoint of this pool member, or empty if the source does not give its address} */
    protected final Optional<Endpoint> memberEndpoint() {
        return Endpoint.poolMember(name(), observation.value("address").map(Value::toString));
    }

    /** {@return true for an object of the same class with the same key in an equal view} */
    @Override
    public final boolean equals(Object other) {
        return other instanceof TypedObject that && that.getClass() == getClass() && that.ref().equals(ref())
            && (that.view == view || that.observation.equals(observation));
    }

    @Override
    public final int hashCode() { return Objects.hash(getClass(), ref()); }

    /** {@return the kind and the name, for people} */
    @Override
    public String toString() { return ref().toString(); }
}
