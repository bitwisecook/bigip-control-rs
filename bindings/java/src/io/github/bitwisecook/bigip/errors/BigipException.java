// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.errors;

import java.util.Objects;
import java.util.Optional;
import java.util.OptionalInt;
import java.util.concurrent.CancellationException;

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
 * {@code orTimeout} gives the JDK {@link java.util.concurrent.TimeoutException}. The run continues.
 *
 * <p>No value of this type or of its fields is null. An absent field is empty.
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
     * The structured fields of one error.
     *
     * @param kind {@code error}, {@code in-doubt}, {@code lost-race} or {@code partial}
     * @param code stable code with a namespace, such as {@code bigip.preview.changed}
     * @param errorClass class of the taxonomy, such as {@code stale}
     * @param message redacted line for a person. It never has the value of a secret
     * @param retry advice: {@code never}, {@code refresh}, {@code after-delay},
     *     {@code inspect-attempt} or {@code operator-action}
     * @param delivery {@code not-sent}, {@code maybe-delivered} or {@code answered}, or empty text
     * @param retryable true if the same call can run again
     * @param run ID of the run, for an error in doubt or a wait that stopped after admission
     * @param attempt attempt of an error in doubt
     * @param winner run that won a lost race
     * @param nativeStatus HTTP status of the device
     * @param record whole record as JSON, with the outcomes of a partial error
     */
    public record Details(String kind, String code, String errorClass, String message, String retry,
                          String delivery, boolean retryable, Optional<String> run, Optional<String> attempt,
                          Optional<String> winner, OptionalInt nativeStatus, String record) {
        /** Makes sure that no field is null. */
        public Details {
            Objects.requireNonNull(kind, "kind");
            Objects.requireNonNull(code, "code");
            Objects.requireNonNull(errorClass, "errorClass");
            Objects.requireNonNull(message, "message");
            Objects.requireNonNull(retry, "retry");
            Objects.requireNonNull(delivery, "delivery");
            Objects.requireNonNull(run, "run");
            Objects.requireNonNull(attempt, "attempt");
            Objects.requireNonNull(winner, "winner");
            Objects.requireNonNull(nativeStatus, "nativeStatus");
            Objects.requireNonNull(record, "record");
        }
    }

    BigipException(Details details) {
        super(details.code() + ": " + details.message());
        this.details = details;
    }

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

    /** {@return all the fields} */
    public Details details() { return details; }

    /** {@return {@code error}, {@code in-doubt}, {@code lost-race} or {@code partial}} */
    public String kind() { return details.kind(); }

    /** {@return the stable code, such as {@code bigip.preview.pending}} */
    public String code() { return details.code(); }

    /** {@return the class of the taxonomy, such as {@code invalid}} */
    public String errorClass() { return details.errorClass(); }

    /** {@return the retry advice, such as {@code refresh}} */
    public String retry() { return details.retry(); }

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

    /** {@return the HTTP status of the device, if there is one} */
    public OptionalInt nativeStatus() { return details.nativeStatus(); }

    /** {@return the whole record as JSON} */
    public String record() { return details.record(); }
}
