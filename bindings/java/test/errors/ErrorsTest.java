// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.ConflictException;
import io.github.bitwisecook.bigip.errors.InDoubtException;
import io.github.bitwisecook.bigip.errors.LostRaceException;
import io.github.bitwisecook.bigip.errors.NotFoundException;
import io.github.bitwisecook.bigip.errors.PartialException;
import io.github.bitwisecook.bigip.errors.RefusedException;
import io.github.bitwisecook.bigip.errors.UnavailableException;
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CompletionException;

/**
 * Reads the shared error fixtures from bindings/tests/test_errors.py, one case a line: the name, a
 * tab and the record. Prints what the Java binding gives for each case, as one JSON line, for the
 * checker to compare with the table. Run it with {@code -ea}: it also checks the fields of each
 * subtype.
 */
public final class ErrorsTest {
    private ErrorsTest() {}

    /** JDK types of a network failure, a timeout or a cancellation. An error in doubt is none of them. */
    private static final List<Class<?>> NEVER = List.of(UncheckedIOException.class, CancellationException.class,
        CompletionException.class);

    public static void main(String[] args) throws Exception {
        var input = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String line; (line = input.readLine()) != null; ) {
            if (line.isBlank()) continue;
            int tab = line.indexOf('\t');
            String name = line.substring(0, tab);
            RuntimeException made = BigipException.fromRecord(line.substring(tab + 1));
            var out = new StringBuilder("{");
            text(out, "name", name);
            if (made instanceof BigipException error) {
                describe(out, error);
                check(name, error);
            } else {
                // Java gives its native cancellation in place of CancelledError.
                assert made instanceof CancellationException : name + ": " + made;
                assert made.getMessage().startsWith("bigip.call.cancelled: ") : made.getMessage();
                out.append(',');
                text(out, "type", "CancelledError");
            }
            out.append(",\"builtin\":[");
            if (made instanceof RuntimeException) out.append("\"RuntimeException\"");
            out.append(']');
            if (made instanceof InDoubtException || made instanceof PartialException) {
                var never = new ArrayList<String>();
                for (var type : NEVER) if (type.isInstance(made)) never.add('"' + type.getSimpleName() + '"');
                out.append(",\"never\":[").append(String.join(",", never)).append(']');
            }
            System.out.println(out.append('}'));
        }
    }

    private static void describe(StringBuilder out, BigipException error) {
        out.append(',');
        text(out, "type", error.getClass().getSimpleName().replace("Exception", "Error"));
        out.append(',');
        text(out, "code", error.code());
        out.append(',');
        text(out, "class", error.errorClass());
        out.append(',');
        text(out, "retry", error.retry());
        out.append(",\"retry_after\":").append(error.retryAfter().map(Duration::toSeconds).orElse(null));
        out.append(',');
        text(out, "delivery", error.delivery());
        out.append(",\"retryable\":").append(error.retryable());
        out.append(",\"in_doubt\":").append(error instanceof InDoubtException);
        out.append(',');
        text(out, "device", error.device().orElse(null));
        out.append(',');
        text(out, "source", error.source().orElse(null));
        out.append(',');
        text(out, "operation", error.operation().orElse(null));
        out.append(",\"attempts\":").append(error.attempts().size());
        out.append(',');
        text(out, "cause", error.getCause() instanceof BigipException cause ? cause.code() : null);
    }

    /** Checks the fields of each subtype that the checker does not see. */
    private static void check(String name, BigipException error) {
        assert error.target().equals(Optional.of("ltm pool /P/checkout")) : name + ": " + error.target();
        assert BigipException.Details.of(error.record()).equals(error.details()) : name;
        switch (name) {
            case "lost-race" -> {
                assert error instanceof ConflictException;
                assert ((LostRaceException) error).winner().equals(Optional.of("run-7.2"));
            }
            case "refused" -> {
                var refused = (RefusedException) error;
                assert refused.step().equals(Optional.of("ltm pool /P/checkout"));
                assert refused.nativeInfo().messageId().equals(Optional.of("0000abcd"));
                assert refused.nativeInfo().text().equals(Optional.of("a value is not valid"));
                assert refused.nativeStatus().getAsInt() == 400;
            }
            case "unavailable-not-sent" -> {
                var first = error.attempts().get(0);
                assert first.at().toEpochMilli() == 1797000000000L;
                assert first.errorClass().equals("unavailable") && first.delivery().equals("not-sent");
                assert first.code().equals("bigip.transport.refused");
                assert error.retryAfter().equals(Optional.of(Duration.ofSeconds(1)));
            }
            case "in-doubt" -> {
                var doubt = (InDoubtException) error;
                assert !doubt.retryable();
                assert doubt.run().equals(Optional.of("run-5960e00da0bef2c5"));
                assert doubt.attempt().equals(Optional.of("run-5960e00da0bef2c5.7"));
                assert doubt.retryClass().equals(Optional.of("once"));
                var last = doubt.lastAttempt().orElseThrow();
                assert last.errorClass().equals("unavailable") && last.delivery().equals("maybe-delivered");
                assert last.code().equals("bigip.transport.lost-reply");
            }
            case "partial" -> {
                var partial = (PartialException) error;
                assert !partial.retryable();
                var outcomes = partial.outcomes();
                assert outcomes.size() == 2;
                assert outcomes.get(0).name().equals("east-a") && outcomes.get(0).error().isEmpty();
                var failed = outcomes.get(1).error().orElseThrow();
                assert outcomes.get(1).name().equals("east-b");
                assert failed instanceof UnavailableException && failed.retryable();
                assert failed.code().equals("bigip.transport.refused");
                assert partial.getSuppressed().length == 1 && partial.getSuppressed()[0] == failed;
                assert partial.getCause() == null;
            }
            case "integrity-with-cause" -> {
                assert error.getCause() instanceof NotFoundException cause && cause.code().equals("bigip.rest.404");
                assert !((BigipException) error.getCause()).retryable();
            }
            default -> {
                assert error.getCause() == null : name;
                assert error.getSuppressed().length == 0 : name;
            }
        }
    }

    private static void text(StringBuilder out, String name, String value) {
        out.append('"').append(name).append("\":");
        if (value == null) {
            out.append("null");
            return;
        }
        out.append('"');
        for (char c : value.toCharArray()) {
            if (c == '"' || c == '\\') out.append('\\');
            if (c < 0x20) out.append(String.format("\\u%04x", (int) c));
            else out.append(c);
        }
        out.append('"');
    }
}
