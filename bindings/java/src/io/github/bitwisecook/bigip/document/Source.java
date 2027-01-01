// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.document;

import io.github.bitwisecook.bigip.Client;
import io.github.bitwisecook.bigip.Json;
import io.github.bitwisecook.bigip.adaptor.DocumentObjects;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.InvalidException;
import io.github.bitwisecook.bigip.errors.NotFoundException;
import io.github.bitwisecook.bigip.model.Network;
import java.time.Instant;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

/** A parsed document, with the answer of the library. */
final class Source {
    final String engine;
    final String text;
    final String version;
    final List<Finding> findings;
    private final Engine classes;
    private final boolean whole;
    private final Object json;
    private final Object root;
    private final Map<String, Map<?, ?>> facts = new LinkedHashMap<>();
    private final Map<String, Block> blocks = new ConcurrentHashMap<>();
    private View view;

    Source(Engine classes, String engine, String type, String text) {
        this.classes = classes;
        this.engine = engine;
        this.text = text;
        whole = type == null;
        try {
            json = Json.read(text);
        } catch (IllegalArgumentException wrong) {
            throw InvalidException.of("bigip.call.argument", "the document is not JSON");
        }
        var reply = (Map<?, ?>) Json.read(Client.offline("{\"version\":1,\"operation\":\"document_read\",\"input\":{"
            + "\"engine\":" + Json.write(engine) + (whole ? "" : ",\"class\":" + Json.write(type))
            + ",\"objects\":true,\"document\":" + text + "}}"));
        if (reply.get("error") instanceof Map<?, ?> error) throw BigipException.fromRecord(Json.write(error));
        var result = (Map<?, ?>) reply.get("result");
        version = (String) result.get("version");
        root = result.get("root");
        findings = ((List<?>) result.get("findings")).stream().map(one -> Finding.of((Map<?, ?>) one)).toList();
        for (var one : (List<?>) result.get("objects")) {
            var object = (Map<?, ?>) one;
            facts.put((String) object.get("path"), object);
        }
    }

    static List<String> texts(Object list) {
        return list instanceof List<?> items ? items.stream().map(String.class::cast).toList() : List.of();
    }

    /** The name of one step of a JSON pointer. */
    static String step(String text) { return text.replace("~1", "/").replace("~0", "~"); }

    Set<String> paths() { return Collections.unmodifiableSet(facts.keySet()); }

    Object root() { return value(root); }

    /** The same path always gives the same object. */
    Block block(String path) {
        return blocks.computeIfAbsent(path, place -> {
            var own = facts.get(place);
            var values = new LinkedHashMap<Object, Object>();
            for (var one : (List<?>) own.get("values")) {
                var pair = (List<?>) one;
                values.put(pair.get(0), pair.get(1));
            }
            var node = new Node(this, own, values);
            var made = own.get("class") instanceof String id ? classes.block(id, node) : null;
            return made == null ? new UnknownBlock(node) : made;
        });
    }

    Object jsonAt(String path) {
        var found = json;
        if (path.isEmpty()) return found;
        for (var step : path.substring(1).split("/", -1)) {
            found = found instanceof List<?> items ? items.get(Integer.parseInt(step)) : ((Map<?, ?>) found).get(step(step));
        }
        return found;
    }

    synchronized View view() {
        if (!whole) {
            throw InvalidException.of("bigip.call.argument", "a block has native objects only in its whole document");
        }
        if (view == null) view = DocumentObjects.view(engine, text);
        return view;
    }

    /** A value of the library in its Java class. */
    Object value(Object value) {
        if (value instanceof List<?> items) {
            // A null of the document can be in a list, so List.copyOf does not fit.
            return items.stream().map(this::value).toList();
        }
        if (!(value instanceof Map<?, ?> form)) return value;
        return switch ((String) form.get("is")) {
            case "object" -> block((String) form.get("path"));
            case "link" -> value(form.get("to"));
            case "device" -> new DeviceLink((String) form.get("path"), texts(form.get("kinds")),
                Optional.ofNullable((String) form.get("address")));
            case "address" -> Network.parse((String) form.get("text"));
            case "time" -> Instant.ofEpochSecond((Long) form.get("seconds"), (Long) form.get("nanoseconds"));
            case "secret" -> value(form.get("value"));
            case "json" -> form.get("value");
            case "map" -> {
                var entries = new LinkedHashMap<String, Object>();
                for (var one : (List<?>) form.get("entries")) {
                    var pair = (List<?>) one;
                    entries.put((String) pair.get(0), value(pair.get(1)));
                }
                yield Collections.unmodifiableMap(entries);
            }
            case "error" -> {
                var why = (String) form.get("text");
                throw switch ((String) form.get("error")) {
                    case "missing" -> InvalidException.of("bigip.document.missing", why);
                    case "no_object" -> NotFoundException.of("bigip.document.no-object", why, null);
                    default -> InvalidException.of("bigip.document.type", why);
                };
            }
            default -> null;
        };
    }
}
