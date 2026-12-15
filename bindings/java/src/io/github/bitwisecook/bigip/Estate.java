// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.Application.ObjectIdentity;

/** Preflight and compensation of isolated BIG-IP estate fixtures. */
public final class Estate {
    private Estate() {}

    /** An open read-only authority source for an estate preview. */
    public sealed interface Reader permits Archive, ReadSession {}

    /**
     * A failed attempt to observe one estate object.
     * @param object affected object
     * @param message read failure description
     * @param classification appliance response class, when available
     * @param delivery request delivery state, when available
     */
    public record ReadDiagnostic(ObjectIdentity object, String message,
                                 Optional<String> classification, Optional<String> delivery) {}

    /**
     * An estate preview whose results remain usable after the readers close.
     * @param steps proposed steps in dependency order
     * @param diagnostics failed observations
     */
    public record ReaderPreview(List<PreviewStep> steps, List<ReadDiagnostic> diagnostics) {
        /** Store copies of the supplied lists. */
        public ReaderPreview {
            steps = List.copyOf(steps);
            diagnostics = List.copyOf(diagnostics);
        }
    }

    /** Proposed change after comparing desired and observed configuration. */
    public enum PreviewAction {
        /** Create an absent object. */ CREATE,
        /** Update an existing object. */ UPDATE,
        /** No change is necessary. */ ALREADY_SATISFIED,
        /** Preconditions for a safe change were not established. */ BLOCKED;

        private static final PreviewAction[] BY_CODE = values();

        private static PreviewAction fromNative(int code) {
            if (code < 1 || code > BY_CODE.length) throw new IllegalStateException("Unknown preview action");
            return BY_CODE[code - 1];
        }
    }

    /**
     * A proposed estate change in dependency order.
     *
     * @param object affected object
     * @param action proposed operation
     * @param activation whether the object activates traffic
     * @param prerequisites identities of required objects
     * @param reason explanation when the operation is blocked
     */
    public record PreviewStep(ObjectIdentity object, PreviewAction action, boolean activation,
                              List<ObjectIdentity> prerequisites, Optional<String> reason) {
        /** Create a step and copy its prerequisites. */
        public PreviewStep { prerequisites = List.copyOf(prerequisites); }
    }

    /**
     * A failed qualification, optionally tied to an object.
     *
     * @param object affected object, if identified
     * @param reason reason the operation is blocked
     */
    public record Blocker(Optional<ObjectIdentity> object, String reason) {}

    /**
     * Readiness of the fixture's proposed changes and inverse operations.
     *
     * @param blockers all failed qualifications in dependency order
     */
    public record Preflight(List<Blocker> blockers) {
        /** Create a preflight result and copy its blockers. */
        public Preflight { blockers = List.copyOf(blockers); }

        /**
         * Report fixture readiness.
         *
         * @return true when each proposed change and inverse was qualified
         */
        public boolean ready() { return blockers.isEmpty(); }
    }

    /** Phase reached by the fixture transaction. */
    public enum Mode {
        /** Forward changes are being applied. */ APPLY,
        /** Compensation still has work pending. */ ROLLBACK,
        /** Forward changes completed. */ COMPLETE,
        /** Compensation completed. */ ROLLED_BACK;

        private static final Mode[] BY_CODE = values();

        private static Mode fromNative(int code) {
            if (code < 1 || code > BY_CODE.length) throw new IllegalStateException("Unknown fixture mode");
            return BY_CODE[code - 1];
        }
    }

    /** Configuration availability in the final fixture. */
    public enum ObservationState {
        /** The configuration could not be established. */ UNKNOWN,
        /** The object is present. */ PRESENT,
        /** The object is absent. */ ABSENT,
        /** The object is absent and has a verified revision. */ VERSIONED_ABSENT;

        private static final ObservationState[] BY_CODE = values();

        private static ObservationState fromNative(int code) {
            if (code < 1 || code > BY_CODE.length) throw new IllegalStateException("Unknown observation state");
            return BY_CODE[code - 1];
        }
    }

    /**
     * One write attempt in forward or reverse transaction order.
     *
     * @param object object targeted by the write
     * @param restoring whether this write compensates a prior change
     * @param applied whether the fixture accepted the write
     */
    public record Receipt(ObjectIdentity object, boolean restoring, boolean applied) {}

    /**
     * Final state of one object in the fixture.
     *
     * @param object observed object
     * @param state configuration availability
     * @param revision verified revision, when available
     * @param owner recorded owner, when available
     * @param restorable whether the configuration can be restored
     * @param configurationJson kind-specific configuration of a present object
     */
    public record Observation(ObjectIdentity object, ObservationState state, Optional<String> revision,
                              Optional<String> owner, boolean restorable, Optional<String> configurationJson) {}

    /**
     * Immutable fixture outcome, including changes and compensation.
     *
     * @param mode current transaction phase
     * @param failure failure diagnostic, when a write did not complete
     * @param writes attempted writes in execution order
     * @param pending objects with unresolved compensation operations
     * @param observations final observed state in dependency order
     */
    public record Outcome(Mode mode, Optional<String> failure, List<Receipt> writes,
                          List<ObjectIdentity> pending, List<Observation> observations) {
        /** Create an outcome and copy its retained records. */
        public Outcome {
            writes = List.copyOf(writes);
            pending = List.copyOf(pending);
            observations = List.copyOf(observations);
        }
    }

    /**
     * Compare the saved observations to the desired estate.
     *
     * @param path path to the UTF-8 estate fixture
     * @return the ordered create, update, satisfied or blocked steps
     * @see #rehearse(Path) complete fixture example
     * @throws IOException if the fixture cannot be read
     * @throws IllegalArgumentException if the fixture is invalid
     */
    public static List<PreviewStep> preview(Path path) throws IOException {
        return preview(Files.readAllBytes(path));
    }

    /**
     * Compare the observations and desired estate in a UTF-8 fixture.
     *
     * @param document the encoded estate fixture
     * @return the ordered preview steps
     * @throws IllegalArgumentException if the fixture is invalid
     */
    public static List<PreviewStep> preview(byte[] document) {
        long handle = Native.preview(Objects.requireNonNull(document));
        try {
            return readSteps(handle);
        } finally {
            Native.freePreview(handle);
        }
    }

    /**
     * Compare an estate manifest against open readers keyed by configuration authority.
     * Missing or failed observations leave dependent steps blocked.
     *
     * Extract the Java SDK. Download
     * <a href="../../../../../fixtures/estate/checkout-rehearsal.json">checkout-rehearsal.json</a>
     * and <a href="../../../../../fixtures/estate/checkout.scf">checkout.scf</a>.
     * Save the complete example as {@code BigipEstateReaders.java} and run
     * <pre>{@code
     * jq '.manifest' checkout-rehearsal.json > checkout-manifest.json
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipEstateReaders.java checkout-manifest.json checkout.scf
     * }</pre>
     * The archive supplies east. The preview blocks DNS publication because no DNS reader was supplied.
     * <img src="../../../../../bindings/java/examples/estate-readers.svg"
     *      alt="Java reads east from SCF and reports unavailable DNS observations before publication.">
     * {@snippet file="BigipEstateReaders.java"}
     *
     * @param manifest path to the UTF-8 estate manifest
     * @param readers open archives or REST and tmsh sessions by authority
     * @return the ordered steps and read diagnostics
     * @throws IOException if the manifest cannot be read
     * @throws IllegalArgumentException if the manifest or authority binding is invalid
     * @throws IllegalStateException if a reader is closed
     */
    public static ReaderPreview preview(Path manifest, Map<String, ? extends Reader> readers) throws IOException {
        return preview(Files.readAllBytes(manifest), readers);
    }

    /**
     * Compare the UTF-8 estate manifest against open readers.
     *
     * @param manifest encoded estate manifest
     * @param readers open archives or REST and tmsh sessions by authority
     * @return the ordered steps and read diagnostics
     * @throws IllegalArgumentException if the manifest or authority binding is invalid
     * @throws IllegalStateException if a reader is closed
     */
    public static ReaderPreview preview(byte[] manifest, Map<String, ? extends Reader> readers) {
        Objects.requireNonNull(manifest);
        var sources = Map.copyOf(readers);
        var borrowed = new Archive.Handle[sources.size()];
        var names = new byte[sources.size()][];
        var archives = new long[sources.size()];
        var sessions = new long[sources.size()];
        int count = 0;
        long preview;
        try {
            for (var source : sources.entrySet()) {
                names[count] = NativeText.encode(source.getKey(), "authority");
                var reader = source.getValue();
                boolean archive = reader instanceof Archive;
                var handle = reader instanceof Archive snapshot ? snapshot.estateHandle()
                    : ((ReadSession) reader).estateHandle();
                (archive ? archives : sessions)[count] = handle.borrow();
                borrowed[count++] = handle;
            }
            preview = Native.previewReaders(manifest, names, sessions, archives);
        } finally {
            while (count > 0) borrowed[--count].returnBorrow();
        }
        try {
            var steps = readSteps(preview);
            int size = Native.diagnosticCount(preview);
            var diagnostics = new ArrayList<ReadDiagnostic>(size);
            for (int index = 0; index < size; index++) {
                diagnostics.add(Native.diagnostic(preview, index));
            }
            return new ReaderPreview(steps, diagnostics);
        } finally {
            Native.freePreview(preview);
        }
    }

    private static List<PreviewStep> readSteps(long handle) {
        int count = Native.previewCount(handle);
        var steps = new ArrayList<PreviewStep>(count);
        for (int index = 0; index < count; index++) {
            var step = Native.previewStep(handle, index);
            var dependencies = new ArrayList<ObjectIdentity>(step.requiresCount());
            for (int dependency = 0; dependency < step.requiresCount(); dependency++) {
                dependencies.add(Native.previewDependency(handle, index, dependency));
            }
            steps.add(new PreviewStep(step.object(), step.action(), step.activation(), dependencies, step.reason()));
        }
        return List.copyOf(steps);
    }

    /**
     * Read a fixture and check forward changes and inverses without applying them.
     *
     * @param path path to the UTF-8 estate fixture
     * @return the qualifications rejected by the fixture
     * @throws IOException if the fixture cannot be read
     * @throws IllegalArgumentException if the fixture is invalid
     */
    public static Preflight preflight(Path path) throws IOException {
        return preflight(Files.readAllBytes(path));
    }

    /**
     * Check a fixture's proposed changes from its UTF-8 document.
     *
     * @param document the encoded estate fixture
     * @return the qualifications rejected by the fixture
     * @throws IllegalArgumentException if the fixture is invalid
     */
    public static Preflight preflight(byte[] document) {
        long handle = Native.check(Objects.requireNonNull(document));
        try {
            int count = Native.blockerCount(handle);
            var blockers = new ArrayList<Blocker>(count);
            for (int index = 0; index < count; index++) blockers.add(Native.blocker(handle, index));
            return new Preflight(blockers);
        } finally {
            Native.freeCheck(handle);
        }
    }

    /**
     * Rehearse a deployment and any resulting compensation against an isolated fixture.
     * Extract the Java SDK and save the complete example below as {@code BigipEstate.java}.
     * With JDK 17 or newer, run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages      *   -cp packages/bigip-control-0.1.0.jar BigipEstate.java /path/to/checkout-rehearsal.json
     * }</pre>
     *
     * <img src="../../../../../bindings/java/examples/estate.svg"
     *      alt="Java applies the LTM changes and compensates them when DNS publication is refused.">
     * Pass {@code --preview} before the fixture path to list the proposed changes.
     * {@snippet file="BigipEstate.java"}
     *
     * @param path path to the UTF-8 estate fixture
     * @return an owned Java value containing the outcome
     * @throws IOException if the fixture cannot be read
     * @throws IllegalArgumentException if the fixture is invalid or fails preflight
     */
    public static Outcome rehearse(Path path) throws IOException {
        return rehearse(Files.readAllBytes(path));
    }

    /**
     * Rehearse a deployment using an encoded fixture document.
     *
     * @param document the UTF-8 estate fixture
     * @return an owned Java value containing the outcome
     * @throws IllegalArgumentException if the fixture is invalid or fails preflight
     */
    public static Outcome rehearse(byte[] document) {
        long handle = Native.start(Objects.requireNonNull(document));
        try {
            var info = Native.info(handle);
            var writes = new ArrayList<Receipt>(info.writes());
            var pending = new ArrayList<ObjectIdentity>(info.pending());
            var observations = new ArrayList<Observation>(info.observations());
            for (int index = 0; index < info.writes(); index++) writes.add(Native.write(handle, index));
            for (int index = 0; index < info.pending(); index++) pending.add(Native.pending(handle, index));
            for (int index = 0; index < info.observations(); index++) observations.add(Native.observation(handle, index));
            return new Outcome(info.mode(), info.failure(), writes, pending, observations);
        } finally {
            Native.freeOutcome(handle);
        }
    }

    private record StepInfo(ObjectIdentity object, PreviewAction action, boolean activation,
                            int requiresCount, Optional<String> reason) {}
    private record Info(Mode mode, Optional<String> failure, int writes, int pending, int observations) {}

    private static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private static native long preview(byte[] document);
        private static native long previewReaders(byte[] document, byte[][] names, long[] sessions, long[] archives);
        private static native int diagnosticCount(long preview);
        private static native ReadDiagnostic diagnostic(long preview, int index);
        private static native void freePreview(long preview);
        private static native int previewCount(long preview);
        private static native StepInfo previewStep(long preview, int index);
        private static native ObjectIdentity previewDependency(long preview, int step, int index);
        private static native long check(byte[] document);
        private static native void freeCheck(long check);
        private static native int blockerCount(long check);
        private static native Blocker blocker(long check, int index);
        private static native long start(byte[] document);
        private static native void freeOutcome(long outcome);
        private static native Info info(long outcome);
        private static native Receipt write(long outcome, int index);
        private static native ObjectIdentity pending(long outcome, int index);
        private static native Observation observation(long outcome, int index);

        private static void fail(byte[] message) {
            throw new IllegalArgumentException(message == null ? "Cannot run BIG-IP fixture" : NativeText.decode(message));
        }

        private static Optional<String> optionalText(byte[] text) {
            return Optional.ofNullable(text).map(NativeText::decode);
        }

        private static ReadDiagnostic decodeDiagnostic(ObjectIdentity object, byte[] message,
                                                       byte[] classification, byte[] delivery) {
            return new ReadDiagnostic(object, NativeText.decode(message), optionalText(classification),
                                      optionalText(delivery));
        }

        private static StepInfo decodeStep(ObjectIdentity object, int action, boolean activation, int requires, byte[] reason) {
            return new StepInfo(object, PreviewAction.fromNative(action), activation, requires, optionalText(reason));
        }

        private static Blocker decodeBlocker(ObjectIdentity object, byte[] reason) {
            return new Blocker(Optional.ofNullable(object), NativeText.decode(reason));
        }

        private static Info decodeInfo(int mode, byte[] failure, int writes, int pending, int observations) {
            return new Info(Mode.fromNative(mode), optionalText(failure), writes, pending, observations);
        }

        private static Observation decodeObservation(ObjectIdentity object, int state, byte[] revision,
                                                      byte[] owner, boolean restorable, byte[] configurationJson) {
            return new Observation(object, ObservationState.fromNative(state), optionalText(revision),
                optionalText(owner), restorable, optionalText(configurationJson));
        }
    }
}
