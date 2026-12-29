// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.transport.Callbacks;
import java.util.Arrays;
import java.util.List;
import java.util.Objects;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

/** Read-only identities and attributed evidence for an estate workload lookup. */
public final class WorkloadAssociations {
    private WorkloadAssociations() {}

    /** The identity the resolver looks up, in either direction. */
    public sealed interface Lookup permits WorkloadId, ObjectId {}

    /**
     * A workload within a provider's namespace.
     * @param provider the workload provider
     * @param name the provider-qualified workload name
     */
    public record WorkloadId(String provider, String name) implements Lookup {
        /** Checks the required fields. */
        public WorkloadId {
            Objects.requireNonNull(provider, "provider");
            Objects.requireNonNull(name, "name");
        }
    }

    /**
     * An object within an estate authority.
     * @param authority the adaptor authority
     * @param key the object key, including any parent
     */
    public record ObjectId(String authority, Key key) implements Lookup {
        /** Checks the required fields. */
        public ObjectId {
            Objects.requireNonNull(authority, "authority");
            Objects.requireNonNull(key, "key");
        }
    }

    /**
     * One relationship between a workload and an object.
     * @param workload the workload identity
     * @param object the authority-qualified object
     * @param ambiguity reason this is only a candidate, or empty for a definite match
     */
    public record Match(WorkloadId workload, ObjectId object, Optional<String> ambiguity) {
        /** Checks the required fields. */
        public Match {
            Objects.requireNonNull(workload, "workload");
            Objects.requireNonNull(object, "object");
            Objects.requireNonNull(ambiguity, "ambiguity");
        }

        /** Makes a definite match between the given identities.
         * @param workload the workload
         * @param object the object
         */
        public Match(WorkloadId workload, ObjectId object) { this(workload, object, Optional.empty()); }
    }

    /**
     * The relationships observed by one source.
     * @param source source identity
     * @param revision opaque source revision, optional only for a partial source with no rows
     * @param associations relationships attributed to this source
     * @param partialReason reason coverage is partial, or empty for complete coverage
     */
    public record Source(String source, Optional<String> revision, List<Match> associations,
                         Optional<String> partialReason) {
        /** Copies the supplied rows and checks the required fields. */
        public Source {
            Objects.requireNonNull(source, "source");
            Objects.requireNonNull(revision, "revision");
            associations = List.copyOf(associations);
            Objects.requireNonNull(partialReason, "partialReason");
        }
    }

    /**
     * Ownership-independent lookup evidence. It grants no write authority.
     * @param lookup the validated selector
     * @param sources coverage and rows attributed to each source
     */
    public record Report(Lookup lookup, List<Source> sources) {
        /** Copies the supplied source list. */
        public Report {
            Objects.requireNonNull(lookup, "lookup");
            sources = List.copyOf(sources);
        }
    }

    /** A blocking resolver, invoked on a virtual thread. */
    @FunctionalInterface
    public interface Resolver {
        /**
         * Resolves the selector. Bound the work and respond to interruption.
         * @param lookup the validated selector
         * @return the independent source observations, or an empty list for no coverage
         * @throws Exception if the provider cannot answer
         */
        List<Source> observe(Lookup lookup) throws Exception;
    }

    /** A resolver with asynchronous I/O. The SDK cancels its pending future when the wait stops. */
    @FunctionalInterface
    public interface AsyncResolver {
        /**
         * Starts resolution on a virtual thread.
         * @param lookup the validated selector
         * @return a cancellable future with independent source observations
         * @throws Exception if the provider cannot start resolution
         */
        CompletableFuture<List<Source>> observe(Lookup lookup) throws Exception;
    }

    static Report lookup(long estate, Lookup lookup, AsyncResolver resolver, long call) {
        var bridge = new Bridge(resolver);
        try {
            Object[] result = switch (lookup) {
                case WorkloadId workload -> Native.estateWorkloadAssociations(estate,
                    new byte[][] {encode(workload.provider()), encode(workload.name())}, null, bridge, call);
                case ObjectId object -> Native.estateWorkloadAssociations(estate,
                    new byte[][] {encode(object.authority())}, ToNative.key(object.key()), bridge, call);
            };
            return new Report(identity((Object[]) result[0]),
                Arrays.stream((Object[]) result[1]).map(value -> source((Object[]) value)).toList());
        } catch (RuntimeException error) {
            if (bridge.failure != null && bridge.failure != error && error.getCause() == null) {
                try {
                    error.initCause(bridge.failure);
                } catch (IllegalStateException alreadySet) {
                    error.addSuppressed(bridge.failure);
                }
            }
            throw error;
        }
    }

    private static byte[] encode(String text) { return NativeText.encode(text, "association text"); }

    private static Lookup identity(Object[] value) {
        String scope = NativeText.decode((byte[]) value[0]);
        return value[1] instanceof byte[] name ? new WorkloadId(scope, NativeText.decode(name))
            : new ObjectId(scope, FromNative.key(value[1]));
    }

    private static Optional<String> optional(Object text) {
        return Optional.ofNullable((byte[]) text).map(NativeText::decode);
    }

    private static Source source(Object[] value) {
        var rows = Arrays.stream((Object[]) value[3]).map(row -> {
            var fields = (Object[]) row;
            return new Match((WorkloadId) identity((Object[]) fields[0]),
                (ObjectId) identity((Object[]) fields[1]), optional(fields[2]));
        }).toList();
        return new Source(NativeText.decode((byte[]) value[0]), optional(value[1]), rows, optional(value[2]));
    }

    private static Object[] encodeMatch(Match match) {
        return new Object[] {new byte[][] {
            encode(match.workload().provider()), encode(match.workload().name()), encode(match.object().authority()),
            match.ambiguity().map(WorkloadAssociations::encode).orElse(null)
        }, ToNative.key(match.object().key())};
    }

    /** The JNI callback owns the answer only while this method is running on its native worker. */
    static final class Bridge {
        private final AsyncResolver resolver;
        private Throwable failure;

        Bridge(AsyncResolver resolver) { this.resolver = resolver; }

        @SuppressWarnings("unused") // JNI
        private boolean observe(Object[] selector, long answer) {
            var reply = new CompletableFuture<List<Source>>();
            Thread worker = null;
            try {
                if (!Native.associationActive(answer)) return false;
                Lookup lookup = identity(selector);
                worker = Thread.ofVirtual().name("bigip-association-resolver").start(() -> resolve(lookup, reply));
                while (Native.associationActive(answer)) {
                    List<Source> sources;
                    try {
                        sources = reply.get(10, TimeUnit.MILLISECONDS);
                    } catch (TimeoutException pending) {
                        continue;
                    }
                    for (var source : sources) {
                        if (!Native.associationActive(answer)) return false;
                        var evidence = new byte[][] {encode(source.source()),
                            source.revision().map(WorkloadAssociations::encode).orElse(null),
                            source.partialReason().map(WorkloadAssociations::encode).orElse(null)};
                        var rows = source.associations().stream().map(WorkloadAssociations::encodeMatch)
                            .toArray(Object[][]::new);
                        if (!Native.associationAdd(answer, evidence, rows)) return false;
                    }
                    return Native.associationActive(answer);
                }
            } catch (Throwable thrown) {
                if (thrown instanceof InterruptedException) Thread.currentThread().interrupt();
                failure = thrown instanceof ExecutionException && thrown.getCause() != null ? thrown.getCause() : thrown;
            } finally {
                if (worker != null && reply.cancel(false)) worker.interrupt();
            }
            return false;
        }

        private void resolve(Lookup lookup, CompletableFuture<List<Source>> reply) {
            try {
                if (reply.isCancelled()) return;
                var pending = Objects.requireNonNull(resolver.observe(lookup), "resolver future");
                reply.whenCompleteAsync((value, error) -> {
                    if (reply.isCancelled()) pending.cancel(false);
                }, Callbacks.VIRTUAL);
                pending.whenComplete((value, error) -> {
                    if (error != null) {
                        reply.completeExceptionally(error);
                    } else {
                        try {
                            reply.complete(List.copyOf(value));
                        } catch (RuntimeException malformed) {
                            reply.completeExceptionally(malformed);
                        }
                    }
                });
            } catch (Throwable thrown) {
                reply.completeExceptionally(thrown);
            }
        }
    }
}
