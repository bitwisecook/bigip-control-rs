// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

import java.time.Duration;
import java.time.Instant;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.OptionalInt;
import java.util.concurrent.CancellationException;
import io.github.bitwisecook.bigip.Json;

/**
 * Base of each error of the device, the plan and the run. It is unchecked and sealed, so a
 * {@code switch} over its subtypes can be complete. The type gives the class of the taxonomy.
 * Handle a class, not a code. A code gives detail for logs, tests and support.
 *
 * <pre>{@code
 * try {
 *     tx.commit();
 * } catch (InDoubtException e) {
 *     keep(e.run().orElseThrow());           // never send again; run.outcome() later
 * } catch (BigipException e) {
 *     switch (e) {
 *         case LostRaceException l -> planAgain(l.winner());
 *         case StaleException s -> readAgain();
 *         default -> throw e;
 *     }
 * }
 * }</pre>
 *
 * <p>{@link #retryable()} is the one retry question. A wait that stops is not this type: an
 * interrupt or a cancelled future gives the JDK {@link CancellationException}, and
 * {@code orTimeout} gives the JDK {@link java.util.concurrent.TimeoutException}. Before admission,
 * a stopped request sends no mutation. After admission, use the admitted run to inspect its outcome.
 *
 * <p>No value of this type or of its fields is null. An absent field is empty. {@link #getCause()}
 * gives the error of the layer below, also a {@code BigipException}.
 */
public abstract sealed class BigipException extends RuntimeException
    permits InvalidException, UnsupportedException, MissingInputException, UnauthenticatedException,
    DeniedException, NotFoundException, ConflictException, StaleException, RefusedException,
    UnavailableException, ExhaustedException, DeadlineException, IntegrityException, InternalException,
    InDoubtException, PartialException, UnknownException {
    private static final long serialVersionUID = 1L;

    /** The fields of an error, as the native library gives them. */
    private final transient Details details;

    /**
     * The native fields of the device. They are for people and tests only.
     *
     * @param status HTTP status of the device
     * @param messageId message ID of the device, such as {@code 01020066}
     * @param text redacted native text
     */
    public record NativeInfo(OptionalInt status, Optional<String> messageId, Optional<String> text) {
        /** Makes sure that no field is null. */
        public NativeInfo {
            Objects.requireNonNull(status, "status");
            Objects.requireNonNull(messageId, "messageId");
            Objects.requireNonNull(text, "text");
        }
    }

    /**
     * One failed try of the exchange.
     *
     * @param at time of the try
     * @param errorClass class of the taxonomy of the try
     * @param delivery {@code not-sent}, {@code maybe-delivered} or {@code answered}
     * @param code stable code of the try
     */
    public record Attempt(Instant at, String errorClass, String delivery, String code) {
        /** Makes sure that no field is null. */
        public Attempt {
            Objects.requireNonNull(at, "at");
            Objects.requireNonNull(errorClass, "errorClass");
            Objects.requireNonNull(delivery, "delivery");
            Objects.requireNonNull(code, "code");
        }
    }

    /**
     * The last try of an error in doubt. It never changes the type of the error.
     *
     * @param errorClass class of the taxonomy of the last try
     * @param delivery {@code not-sent}, {@code maybe-delivered} or {@code answered}
     * @param code stable code of the last try
     */
    public record LastAttempt(String errorClass, String delivery, String code) {
        /** Makes sure that no field is null. */
        public LastAttempt {
            Objects.requireNonNull(errorClass, "errorClass");
            Objects.requireNonNull(delivery, "delivery");
            Objects.requireNonNull(code, "code");
        }
    }

    /**
     * The structured fields of one error: the record of the core, with typed fields.
     *
     * @param kind {@code error}, {@code in-doubt}, {@code lost-race} or {@code partial}
     * @param code stable code with a namespace, such as {@code bigip.preview.changed}
     * @param errorClass class of the taxonomy, such as {@code stale}
     * @param message redacted line for a person. It never has the value of a secret
     * @param retry advice: {@code never}, {@code refresh}, {@code after-delay},
     *     {@code inspect-attempt} or {@code operator-action}
     * @param retryAfter delay of the advice {@code after-delay}
     * @param delivery {@code not-sent}, {@code maybe-delivered} or {@code answered}, or empty text
     * @param retryable true if the same call can run again
     * @param retryClass retry class of the step, such as {@code once}
     * @param operation name of the operation, such as {@code adaptor.commit}
     * @param target object that the error is about
     * @param device authority of the device
     * @param source layer and driver, such as {@code driver:rest}
     * @param nativeInfo native fields of the device
     * @param attempts failed tries of the exchange, oldest first
     * @param run ID of the run, for an error in doubt or a wait that stopped after admission
     * @param attempt attempt of an error in doubt
     * @param winner run that won a lost race
     * @param step step that the device refused
     * @param lastAttempt last try of an error in doubt
     * @param outcomes each item of a partial error, with its error if it failed
     * @param cause error of the layer below
     * @param record whole record as JSON
     */
    public record Details(String kind, String code, String errorClass, String message, String retry,
                          Optional<Duration> retryAfter, String delivery, boolean retryable,
                          Optional<String> retryClass, Optional<String> operation, Optional<String> target,
                          Optional<String> device, Optional<String> source, NativeInfo nativeInfo,
                          List<Attempt> attempts, Optional<String> run, Optional<String> attempt,
                          Optional<String> winner, Optional<String> step, Optional<LastAttempt> lastAttempt,
                          List<Item> outcomes, Optional<Details> cause, String record) {
        /**
         * One item or participant of a partial error.
         *
         * @param name name of the item
         * @param error fields of its error, or empty if it succeeded
         */
        public record Item(String name, Optional<Details> error) {
            /** Makes sure that no field is null. */
            public Item {
                Objects.requireNonNull(name, "name");
                Objects.requireNonNull(error, "error");
            }
        }

        /** Makes sure that no field is null, and copies the lists. */
        public Details {
            Objects.requireNonNull(kind, "kind");
            Objects.requireNonNull(code, "code");
            Objects.requireNonNull(errorClass, "errorClass");
            Objects.requireNonNull(message, "message");
            Objects.requireNonNull(retry, "retry");
            Objects.requireNonNull(retryAfter, "retryAfter");
            Objects.requireNonNull(delivery, "delivery");
            Objects.requireNonNull(retryClass, "retryClass");
            Objects.requireNonNull(operation, "operation");
            Objects.requireNonNull(target, "target");
            Objects.requireNonNull(device, "device");
            Objects.requireNonNull(source, "source");
            Objects.requireNonNull(nativeInfo, "nativeInfo");
            attempts = List.copyOf(attempts);
            Objects.requireNonNull(run, "run");
            Objects.requireNonNull(attempt, "attempt");
            Objects.requireNonNull(winner, "winner");
            Objects.requireNonNull(step, "step");
            Objects.requireNonNull(lastAttempt, "lastAttempt");
            outcomes = List.copyOf(outcomes);
            Objects.requireNonNull(cause, "cause");
            Objects.requireNonNull(record, "record");
        }

        /**
         * Reads the record of the core, as {@code bigip_error_record} gives it. Only the packages
         * of this binding use it; a program uses {@link BigipException#fromRecord}.
         *
         * <p>The record gives the class. This method never decides a class from a code or a
         * message. A class that this version does not know, an error in doubt, a partial error, and
         * the classes {@code integrity} and {@code internal} are never retryable.
         *
         * @param record the record as JSON
         * @return the fields
         * @throws IllegalArgumentException if the text is not a record
         */
        public static Details of(String record) {
            Objects.requireNonNull(record, "record");
            if (!(Json.read(record) instanceof Map<?, ?> fields)) {
                throw new IllegalArgumentException("The error record is not a JSON object");
            }
            return of(fields, record);
        }

        private static Details of(Map<?, ?> fields, String record) {
            String kind = text(fields, "kind").orElse("error");
            String errorClass = text(fields, "class").orElse("internal");
            Map<?, ?> retry = map(fields, "retry");
            String advice = fields.get("retry") instanceof String text ? text : text(retry, "advice").orElse("never");
            Optional<Duration> retryAfter = number(retry, "seconds").map(Duration::ofSeconds);
            Map<?, ?> nativeFields = map(fields, "native");
            Long status = number(nativeFields, "status").orElse(0L);
            var nativeInfo = new NativeInfo(status == 0 ? OptionalInt.empty() : OptionalInt.of(status.intValue()),
                text(nativeFields, "message_id"), text(nativeFields, "text"));
            var attempts = new ArrayList<Attempt>();
            if (fields.get("attempts") instanceof List<?> items) {
                for (var item : items) {
                    if (item instanceof Map<?, ?> attempt) {
                        attempts.add(new Attempt(Instant.ofEpochMilli(number(attempt, "at").orElse(0L)),
                            text(attempt, "class").orElse(""), text(attempt, "delivery").orElse(""),
                            text(attempt, "code").orElse("")));
                    }
                }
            }
            Optional<LastAttempt> lastAttempt = fields.get("last_attempt") instanceof Map<?, ?> last
                ? Optional.of(new LastAttempt(text(last, "class").orElse(errorClass),
                    text(last, "delivery").orElse(""), text(last, "code").orElse("")))
                : Optional.empty();
            var outcomes = new ArrayList<Item>();
            if (fields.get("outcomes") instanceof List<?> items) {
                for (var item : items) {
                    if (item instanceof List<?> pair && pair.size() == 2 && pair.get(0) instanceof String name) {
                        outcomes.add(new Item(name, pair.get(1) instanceof Map<?, ?> error
                            ? Optional.of(of(error, Json.write(error))) : Optional.empty()));
                    }
                }
            }
            Optional<Details> cause = fields.get("cause") instanceof Map<?, ?> below
                ? Optional.of(of(below, Json.write(below))) : Optional.empty();
            boolean retryable = Boolean.TRUE.equals(fields.get("retryable"))
                && ("error".equals(kind) || "lost-race".equals(kind))
                && KNOWN.contains(errorClass) && !"integrity".equals(errorClass) && !"internal".equals(errorClass);
            return new Details(kind, text(fields, "code").orElse(""), errorClass,
                text(fields, "message").orElse(""), advice, retryAfter, text(fields, "delivery").orElse(""),
                retryable, text(fields, "retry_class"), text(map(fields, "operation"), "name"),
                text(map(fields, "target"), "object"), text(map(fields, "device"), "authority"),
                text(fields, "source"), nativeInfo, attempts, text(fields, "run"), text(fields, "attempt"),
                text(fields, "winner"), text(fields, "step"), lastAttempt, outcomes, cause, record);
        }

        private static final java.util.Set<String> KNOWN = java.util.Set.of("invalid", "unsupported",
            "missing-input", "unauthenticated", "denied", "not-found", "conflict", "stale", "refused",
            "unavailable", "exhausted", "deadline", "cancelled", "integrity", "internal");

        private static Map<?, ?> map(Map<?, ?> fields, String name) {
            return fields.get(name) instanceof Map<?, ?> map ? map : Map.of();
        }

        private static Optional<String> text(Map<?, ?> fields, String name) {
            return fields.get(name) instanceof String text ? Optional.of(text) : Optional.empty();
        }

        private static Optional<Long> number(Map<?, ?> fields, String name) {
            return fields.get(name) instanceof Long number ? Optional.of(number) : Optional.empty();
        }
    }

    BigipException(Details details) {
        super(details.code() + ": " + details.message());
        this.details = details;
        details.cause().ifPresent(cause -> initCause(describe(cause)));
    }

    /**
     * Makes the exception of a record, such as one that a journal or the bridge kept. It gives the
     * same type and fields as the call that failed, with the cause chain.
     *
     * @param record the record as JSON, as {@link #record()} gives it
     * @return the exception: a {@code BigipException}, or a {@link CancellationException} for the
     *     class {@code cancelled}
     * @throws IllegalArgumentException if the text is not a record
     */
    public static RuntimeException fromRecord(String record) { return of(Details.of(record)); }

    /**
     * Makes the exception of the type that the kind and the class give. Only the packages of this
     * binding use it.
     *
     * <p>The class {@code cancelled} gives the JDK {@link CancellationException}, because Java has a
     * native cancellation. Its message names the run if it was admitted.
     *
     * @param details fields of the error
     * @return the exception
     */
    public static RuntimeException of(Details details) {
        if ("cancelled".equals(details.errorClass()) && "error".equals(details.kind())) {
            return new CancellationException(details.code() + ": " + details.message()
                + details.run().map(run -> " (run " + run + ")").orElse(""));
        }
        return describe(details);
    }

    /**
     * Makes the exception of the type that the kind and the class give, for a list of problems
     * such as the blockers of a preview. Only the packages of this binding use it. A class that
     * this version does not know, and the class {@code cancelled}, give {@link UnknownException}.
     *
     * @param details fields of the error
     * @return the exception
     */
    public static BigipException describe(Details details) {
        switch (details.kind()) {
            case "in-doubt": return new InDoubtException(details);
            case "lost-race": return new LostRaceException(details);
            case "partial": return new PartialException(details);
            default: break;
        }
        return switch (details.errorClass()) {
            case "invalid" -> "bigip.view.not-loaded".equals(details.code())
                ? new NotLoadedException(details) : new InvalidException(details);
            case "unsupported" -> new UnsupportedException(details);
            case "missing-input" -> new MissingInputException(details);
            case "unauthenticated" -> new UnauthenticatedException(details);
            case "denied" -> new DeniedException(details);
            case "not-found" -> new NotFoundException(details);
            case "conflict" -> new ConflictException(details);
            case "stale" -> new StaleException(details);
            case "refused" -> new RefusedException(details);
            case "unavailable" -> new UnavailableException(details);
            case "exhausted" -> new ExhaustedException(details);
            case "deadline" -> new DeadlineException(details);
            case "integrity" -> new IntegrityException(details);
            case "internal" -> new InternalException(details);
            default -> new UnknownException(details);
        };
    }

    /** Makes an exception that this binding finds, and not the native library. */
    static Details local(String errorClass, String code, String message, String target) {
        var record = new LinkedHashMap<String, Object>();
        record.put("kind", "error");
        record.put("code", code);
        record.put("class", errorClass);
        record.put("message", message);
        record.put("retry", Map.of("advice", "never"));
        record.put("delivery", "not-sent");
        record.put("retryable", false);
        if (target != null) record.put("target", Map.of("object", target));
        return Details.of(Json.write(record));
    }

    /** {@return all the fields} */
    public Details details() { return details; }

    /** {@return {@code error}, {@code in-doubt}, {@code lost-race} or {@code partial}} */
    public String kind() { return details.kind(); }

    /** {@return the stable code, such as {@code bigip.preview.pending}} */
    public String code() { return details.code(); }

    /** {@return the class of the taxonomy, such as {@code invalid}} */
    public String errorClass() { return details.errorClass(); }

    /** {@return the redacted line for a person, with no code} */
    public String text() { return details.message(); }

    /** {@return the retry advice, such as {@code refresh}} */
    public String retry() { return details.retry(); }

    /** {@return the delay of the advice {@code after-delay}, if there is one} */
    public Optional<Duration> retryAfter() { return details.retryAfter(); }

    /** {@return the retry class of the step, such as {@code once}, if there is one} */
    public Optional<String> retryClass() { return details.retryClass(); }

    /** {@return the delivery that the transport reported, or empty text} */
    public String delivery() { return details.delivery(); }

    /**
     * Tells if the same call can run again. It is the one retry question, also for a helper that
     * walks the cause chain. It is false for {@link InDoubtException}, {@link PartialException},
     * {@link IntegrityException} and {@link InternalException}.
     *
     * @return true if a second try of the same request is safe
     */
    public boolean retryable() { return details.retryable(); }

    /** {@return the ID of the run, if there is one; {@code adaptor.run(id)} finds it} */
    public Optional<String> run() { return details.run(); }

    /** {@return the name of the operation, such as {@code adaptor.commit}, if there is one} */
    public Optional<String> operation() { return details.operation(); }

    /** {@return the object that the error is about, if there is one} */
    public Optional<String> target() { return details.target(); }

    /** {@return the authority of the device, if there is one} */
    public Optional<String> device() { return details.device(); }

    /** {@return the layer and the driver, such as {@code driver:rest}, if there is one} */
    public Optional<String> source() { return details.source(); }

    /** {@return the native fields of the device, for people and tests only} */
    public NativeInfo nativeInfo() { return details.nativeInfo(); }

    /** {@return the HTTP status of the device, if there is one} */
    public OptionalInt nativeStatus() { return details.nativeInfo().status(); }

    /** {@return the failed tries of the exchange, oldest first} */
    public List<Attempt> attempts() { return details.attempts(); }

    /** {@return the whole record as JSON} */
    public String record() { return details.record(); }
}
