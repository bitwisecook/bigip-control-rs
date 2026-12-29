// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import io.github.bitwisecook.bigip.Json;
import io.github.bitwisecook.bigip.NativeText;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;

/**
 * A search in one pinned inventory revision. All criteria must match.
 * @param criteria name, field and address predicates
 * @param kind catalogue kind, or empty to include all observed kinds
 * @param partition partition, or empty to include all observed partitions
 * @param fields retained observation fields. An absent projection keeps all observed fields,
 *     while a present empty list keeps identity and provenance
 */
public record InventorySearch(List<Criterion> criteria, Optional<String> kind,
                              Optional<String> partition, Optional<List<String>> fields) {
    /** Keeps an immutable copy of the input lists. */
    public InventorySearch {
        criteria = List.copyOf(criteria);
        Objects.requireNonNull(kind);
        Objects.requireNonNull(partition);
        fields = fields.map(List::copyOf);
    }

    /** @param criteria predicates across all observed objects, retaining all fields */
    public InventorySearch(List<Criterion> criteria) {
        this(criteria, Optional.empty(), Optional.empty(), Optional.empty());
    }

    /** One predicate against an observed object. */
    public sealed interface Criterion permits Name, Field, Address {}

    /**
     * Fuzzy name or case-insensitive substring.
     * @param text name fragment
     * @param maxEdits maximum edit distance, from zero through 255
     */
    public record Name(String text, int maxEdits) implements Criterion {}

    /**
     * A comparison against one observed catalogue field.
     * @param field field name
     * @param test comparison
     */
    public record Field(String field, FieldTest test) implements Criterion {}

    /**
     * IP address match using the route domain as written.
     * @param ip numeric IP without a port or route domain
     * @param field field to inspect, or empty to search across observed fields
     * @param domain route-domain selector
     */
    public record Address(String ip, Optional<String> field, RouteDomain domain) implements Criterion {}

    /** A comparison against an observed field. */
    public sealed interface FieldTest permits Equals, TextContains, OpaqueContains, FieldState {}

    /** @param value exact typed value */
    public record Equals(Value value) implements FieldTest {}

    /** @param text substring of known text */
    public record TextContains(String text) implements FieldTest {}

    /** @param text substring of an opaque observation */
    public record OpaqueContains(String text) implements FieldTest {}

    /** Explicit field states. */
    public enum FieldState implements FieldTest {
        /** A field with a null value. */ NULL,
        /** A field observed to be unset. */ UNSET
    }

    /** A selector for the route domain written in an observation. */
    public sealed interface RouteDomain permits WrittenDomain, ExactDomain {}

    /** Domain selectors that do not name a number. */
    public enum WrittenDomain implements RouteDomain {
        /** Include addresses with any or no written domain. */ ANY,
        /** Include only addresses without a written domain. */ UNQUALIFIED
    }

    /** @param id route-domain ID as an unsigned 32-bit number */
    public record ExactDomain(long id) implements RouteDomain {}

    byte[] encode() {
        var document = new LinkedHashMap<String, Object>();
        kind.ifPresent(value -> document.put("kind", value));
        partition.ifPresent(value -> document.put("partition", value));
        fields.ifPresent(value -> document.put("fields", value));
        document.put("criteria", criteria.stream().map(InventorySearch::criterion).toList());
        return NativeText.encode(Json.write(document), "inventory search");
    }

    private static Map<String, ?> criterion(Criterion criterion) {
        return switch (criterion) {
            case Name name -> Map.of("type", "name", "text", name.text(), "max_edits", name.maxEdits());
            case Field field -> Map.of("type", "field", "field", field.field(), "test", comparison(field.test()));
            case Address address -> {
                var document = new LinkedHashMap<String, Object>();
                document.put("type", "address");
                document.put("ip", Objects.requireNonNull(address.ip()));
                address.field().ifPresent(value -> document.put("field", value));
                document.put("route_domain", switch (address.domain()) {
                    case WrittenDomain.ANY -> Map.of("mode", "any");
                    case WrittenDomain.UNQUALIFIED -> Map.of("mode", "unqualified");
                    case ExactDomain exact -> Map.of("mode", "exact", "id", exact.id());
                });
                yield document;
            }
        };
    }

    private static Map<String, ?> comparison(FieldTest test) {
        return switch (test) {
            case Equals equal -> Map.of("match", "equals", "value", atom(equal.value()));
            case TextContains text -> Map.of("match", "text-contains", "value", text.text());
            case OpaqueContains text -> Map.of("match", "opaque-contains", "value", text.text());
            case FieldState.NULL -> Map.of("match", "null");
            case FieldState.UNSET -> Map.of("match", "unset");
        };
    }

    private static Map<String, ?> atom(Value value) {
        return switch (value) {
            case Value.Text text -> Map.of("type", "text", "value", text.text());
            case Value.Number number -> Map.of("type", "integer", "value", Long.toString(number.value()));
            case Value.Flag flag -> Map.of("type", "flag", "value", flag.value());
            case Value.Address address -> Map.of("type", "address", "value", address.text());
            case Value.Endpoint endpoint -> Map.of("type", "endpoint", "value", endpoint.text());
            case Value.Items items -> Map.of("type", "list", "value", items.items().stream()
                .map(InventorySearch::atom).toList());
        };
    }
}
