// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.math.BigInteger;
import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Reads and writes the JSON of the native library. Only the packages of this binding use it. An object gives a {@link Map}, an array a {@link List}, a
 * number a {@link Long} or a {@link Double}, and {@code null} gives null.
 */
public final class Json {
    private final String text;
    private final boolean exactIntegers;
    private int at;

    private Json(String text, boolean exactIntegers) {
        this.text = text;
        this.exactIntegers = exactIntegers;
    }

    /**
     * Reads one JSON value.
     *
     * @param text the JSON text
     * @return the value
     * @throws IllegalArgumentException if the text is not one JSON value
     */
    public static Object read(String text) { return read(text, false); }

    /**
     * Reads a JSON value, preserving integral tokens as {@link BigInteger}.
     * @param text JSON text
     * @return the decoded value
     */
    public static Object readExactIntegers(String text) { return read(text, true); }

    private static Object read(String text, boolean exactIntegers) {
        var json = new Json(text, exactIntegers);
        Object value = json.value();
        json.space();
        if (json.at != text.length()) throw json.fail("text after the value");
        return value;
    }

    /**
     * Writes a value that {@link #read} gave, as compact JSON.
     *
     * @param value the value
     * @return the JSON text
     */
    public static String write(Object value) {
        var out = new StringBuilder();
        write(value, out);
        return out.toString();
    }

    private static void write(Object value, StringBuilder out) {
        switch (value) {
            case null -> out.append("null");
            case Map<?, ?> map -> {
                out.append('{');
                boolean first = true;
                for (var entry : map.entrySet()) {
                    if (!first) out.append(',');
                    first = false;
                    write(String.valueOf(entry.getKey()), out);
                    out.append(':');
                    write(entry.getValue(), out);
                }
                out.append('}');
            }
            case List<?> list -> {
                out.append('[');
                for (int i = 0; i < list.size(); i++) {
                    if (i > 0) out.append(',');
                    write(list.get(i), out);
                }
                out.append(']');
            }
            case String text -> {
                out.append('"');
                for (char c : text.toCharArray()) {
                    switch (c) {
                        case '"' -> out.append("\\\"");
                        case '\\' -> out.append("\\\\");
                        case '\n' -> out.append("\\n");
                        case '\r' -> out.append("\\r");
                        case '\t' -> out.append("\\t");
                        default -> {
                            if (c < 0x20) out.append(String.format("\\u%04x", (int) c));
                            else out.append(c);
                        }
                    }
                }
                out.append('"');
            }
            default -> out.append(value);
        }
    }

    private IllegalArgumentException fail(String why) {
        return new IllegalArgumentException("The error record is not valid JSON: " + why + " at " + at);
    }

    private void space() {
        while (at < text.length() && " \t\r\n".indexOf(text.charAt(at)) >= 0) at++;
    }

    private char next() {
        space();
        if (at >= text.length()) throw fail("end of text");
        return text.charAt(at);
    }

    private void expect(char c) {
        if (next() != c) throw fail("no '" + c + "'");
        at++;
    }

    private void word(String word) {
        if (!text.startsWith(word, at)) throw fail("unknown word");
        at += word.length();
    }

    private Object value() {
        return switch (next()) {
            case '{' -> object();
            case '[' -> array();
            case '"' -> string();
            case 't' -> { word("true"); yield Boolean.TRUE; }
            case 'f' -> { word("false"); yield Boolean.FALSE; }
            case 'n' -> { word("null"); yield null; }
            default -> number();
        };
    }

    private Map<String, Object> object() {
        expect('{');
        var map = new LinkedHashMap<String, Object>();
        if (next() == '}') {
            at++;
            return Collections.unmodifiableMap(map);
        }
        while (true) {
            if (next() != '"') throw fail("no name");
            String name = string();
            expect(':');
            map.put(name, value());
            if (next() == ',') {
                at++;
                continue;
            }
            expect('}');
            return Collections.unmodifiableMap(map);
        }
    }

    private List<Object> array() {
        expect('[');
        var list = new ArrayList<Object>();
        if (next() == ']') {
            at++;
            return Collections.unmodifiableList(list);
        }
        while (true) {
            list.add(value());
            if (next() == ',') {
                at++;
                continue;
            }
            expect(']');
            return Collections.unmodifiableList(list);
        }
    }

    private String string() {
        expect('"');
        var out = new StringBuilder();
        while (true) {
            if (at >= text.length()) throw fail("end of text in a string");
            char c = text.charAt(at++);
            if (c == '"') return out.toString();
            if (c != '\\') {
                out.append(c);
                continue;
            }
            if (at >= text.length()) throw fail("end of text in a string");
            char escaped = text.charAt(at++);
            switch (escaped) {
                case '"', '\\', '/' -> out.append(escaped);
                case 'b' -> out.append('\b');
                case 'f' -> out.append('\f');
                case 'n' -> out.append('\n');
                case 'r' -> out.append('\r');
                case 't' -> out.append('\t');
                case 'u' -> {
                    if (at + 4 > text.length()) throw fail("short escape");
                    try {
                        out.append((char) Integer.parseInt(text.substring(at, at + 4), 16));
                    } catch (NumberFormatException e) {
                        throw fail("bad escape");
                    }
                    at += 4;
                }
                default -> throw fail("bad escape");
            }
        }
    }

    private Number number() {
        int start = at;
        while (at < text.length() && "+-0123456789.eE".indexOf(text.charAt(at)) >= 0) at++;
        String number = text.substring(start, at);
        if (number.isEmpty()) throw fail("no value");
        try {
            if (number.indexOf('.') < 0 && number.indexOf('e') < 0 && number.indexOf('E') < 0) {
                return exactIntegers ? new BigInteger(number) : Long.valueOf(number);
            }
            return Double.parseDouble(number);
        } catch (NumberFormatException e) {
            throw fail("bad number");
        }
    }
}
