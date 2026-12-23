// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.TreeMap;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.driver.Driver;
import io.github.bitwisecook.bigip.model.ObjectIdentity;
import io.github.bitwisecook.bigip.secret.SecretAgent;
import io.github.bitwisecook.bigip.secret.SecretToken;

/**
 * Compares an estate with its manifest, and runs deployments on a fixture in memory. It
 * does not write to a device.
 */
public final class Estate {
    private Estate() {}

    /**
     * Read that failed during a preview.
     * @param object object that the library did not read
     * @param message description of the failure
     * @param classification class of the reply from the device, if there is one
     * @param delivery what is known about the delivery of the request
     */
    public record ReadDiagnostic(ObjectIdentity object, String message,
                                 Optional<String> classification, Optional<String> delivery) {}

    /**
     * Estate preview and the reads that failed. It does not depend on the drivers.
     * @param steps steps, in dependency order
     * @param diagnostics reads that failed
     */
    public record DriverPreview(List<PreviewStep> steps, List<ReadDiagnostic> diagnostics) {
        /** Keeps immutable copies of the lists. */
        public DriverPreview {
            steps = List.copyOf(steps);
            diagnostics = List.copyOf(diagnostics);
        }
    }

    /** Action that a step must do to the observed object. */
    public enum PreviewAction {
        /** Create the object. */ CREATE,
        /** Change the object. */ UPDATE,
        /** Do nothing. */ ALREADY_SATISFIED,
        /** The library cannot make sure that the change is safe. */ BLOCKED;

        private static final PreviewAction[] BY_CODE = values();

        private static PreviewAction fromNative(int code) {
            if (code < 1 || code > BY_CODE.length) throw new IllegalStateException("Unknown preview action");
            return BY_CODE[code - 1];
        }
    }

    /**
     * One step of an estate preview.
     *
     * @param object object to change
     * @param action action that is necessary
     * @param activation true if the step sends traffic to the object
     * @param prerequisites objects that must be ready first
     * @param reason reason why the step is blocked
     */
    public record PreviewStep(ObjectIdentity object, PreviewAction action, boolean activation,
                              List<ObjectIdentity> prerequisites, Optional<String> reason) {
        /** Keeps an immutable copy of the prerequisites. */
        public PreviewStep { prerequisites = List.copyOf(prerequisites); }
    }

    /**
     * One reason why a deployment is not safe.
     *
     * @param object object with the problem, or empty if the reason applies to the full
     *     estate
     * @param reason reason, as text for people
     */
    public record Blocker(Optional<ObjectIdentity> object, String reason) {}

    /**
     * Result of the checks before a fixture deployment.
     *
     * @param blockers all the reasons against the deployment, in dependency order
     */
    public record Preflight(List<Blocker> blockers) {
        /** Keeps an immutable copy of the blockers. */
        public Preflight { blockers = List.copyOf(blockers); }

        /**
         * Tells if the deployment can run.
         *
         * @return true if there are no blockers
         */
        public boolean ready() { return blockers.isEmpty(); }
    }

    /** Phase that the transaction reached. */
    public enum Mode {
        /** The changes are not complete. */ APPLY,
        /** The rollback is not complete. */ ROLLBACK,
        /** The changes are complete. */ COMPLETE,
        /** The rollback is complete. */ ROLLED_BACK;

        private static final Mode[] BY_CODE = values();

        private static Mode fromNative(int code) {
            if (code < 1 || code > BY_CODE.length) throw new IllegalStateException("Unknown fixture mode");
            return BY_CODE[code - 1];
        }
    }

    /** State of an object in the fixture. */
    public enum ObservationState {
        /** The observation does not show if the object exists. */ UNKNOWN,
        /** The object exists. */ PRESENT,
        /** The object does not exist. */ ABSENT,
        /** The object does not exist, and the authority gave a revision for its absence. */ VERSIONED_ABSENT;

        private static final ObservationState[] BY_CODE = values();

        private static ObservationState fromNative(int code) {
            if (code < 1 || code > BY_CODE.length) throw new IllegalStateException("Unknown observation state");
            return BY_CODE[code - 1];
        }
    }

    /**
     * One write that the transaction tried.
     *
     * @param object object to change
     * @param restoring true if the write puts back an earlier state
     * @param applied false if the fixture refused the write
     */
    public record Receipt(ObjectIdentity object, boolean restoring, boolean applied) {}

    /**
     * Final state of one object in the fixture.
     *
     * @param object the observed object
     * @param state state of the object
     * @param revision revision, if there is one
     * @param owner owner, if the observation names one
     * @param restorable true if the configuration is sufficient to put the object back
     * @param configurationJson JSON configuration of an object that exists
     */
    public record Observation(ObjectIdentity object, ObservationState state, Optional<String> revision,
                              Optional<String> owner, boolean restorable, Optional<String> configurationJson) {}

    /**
     * Result of a fixture deployment.
     *
     * @param mode phase that the transaction reached
     * @param failure description of the failure, if there is one
     * @param writes writes, in the order that the transaction tried them
     * @param pending objects that the rollback did not put back
     * @param observations final state of each object, in dependency order
     */
    public record Outcome(Mode mode, Optional<String> failure, List<Receipt> writes,
                          List<ObjectIdentity> pending, List<Observation> observations) {
        /** Keeps immutable copies of the lists. */
        public Outcome {
            writes = List.copyOf(writes);
            pending = List.copyOf(pending);
            observations = List.copyOf(observations);
        }
    }

    /**
     * Compares the manifest and the observations of a fixture file.
     *
     * @param path path of the fixture
     * @return the steps, in dependency order
     * @see #rehearse(Path) example
     * @throws IOException if the file is not readable
     * @throws IllegalArgumentException if the fixture is not valid
     */
    public static List<PreviewStep> preview(Path path) throws IOException {
        return preview(Files.readAllBytes(path));
    }

    /**
     * Compares the manifest and the observations of a fixture.
     *
     * @param document fixture in UTF-8 JSON
     * @return the steps, in dependency order
     * @throws IllegalArgumentException if the fixture is not valid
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
     * Compares an estate manifest with the drivers of its authorities, over connections that need no
     * password from the program.
     *
     * @param manifest path of the estate manifest
     * @param drivers for each authority, one REST, tmsh or archive driver
     * @return the steps and the reads that failed
     * @throws IOException if the manifest is not readable
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the manifest or an authority name
     *     is not valid
     */
    public static DriverPreview preview(Path manifest, Map<String, ? extends Iterable<? extends Driver>> drivers)
        throws IOException {
        return preview(manifest, drivers, Providers.inMemory());
    }

    /**
     * Compares an estate manifest with the drivers of its authorities. It only reads. If a read
     * fails or an authority has no driver, the steps that depend on it are blocked.
     *
     * <p>Extract the Java SDK. Download
     * <a href="../../../../../../fixtures/estate/checkout-rehearsal.json">checkout-rehearsal.json</a>
     * and <a href="../../../../../../fixtures/estate/checkout.scf">checkout.scf</a>. Then run
     * <pre>{@code
     * jq '.manifest' checkout-rehearsal.json > checkout-manifest.json
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar java/examples/estate/BigipEstateReaders.java \
     *   checkout-manifest.json checkout.scf
     * }</pre>
     * The archive supplies the east authority. The DNS authority has no driver, thus
     * the preview blocks the DNS publication.
     * <img src="../../../../../../bindings/java/examples/estate-readers.svg"
     *      alt="Java reads east from SCF and reports unavailable DNS observations before publication.">
     * {@snippet file="estate/BigipEstateReaders.java"}
     *
     * @param manifest path of the estate manifest
     * @param drivers for each authority, one REST, tmsh or archive driver
     * @param providers credentials of the accounts, and the resolver of an archive passphrase
     * @return the steps and the reads that failed
     * @throws IOException if the manifest is not readable
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the manifest or an authority name
     *     is not valid
     */
    public static DriverPreview preview(Path manifest, Map<String, ? extends Iterable<? extends Driver>> drivers,
                                        Providers providers) throws IOException {
        return preview(Files.readAllBytes(manifest), drivers, providers);
    }

    /**
     * Compares an estate manifest with the drivers of its authorities. It only reads.
     *
     * @param manifest estate manifest in UTF-8 JSON
     * @param drivers for each authority, one REST, tmsh or archive driver
     * @param providers credentials of the accounts, and the resolver of an archive passphrase
     * @return the steps and the reads that failed
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the manifest or an authority name
     *     is not valid
     */
    public static DriverPreview preview(byte[] manifest, Map<String, ? extends Iterable<? extends Driver>> drivers,
                                        Providers providers) {
        Objects.requireNonNull(manifest, "manifest");
        long natives = AsyncAdaptor.openDrivers(drivers);
        try {
            return RawRequest.run(Objects.requireNonNull(providers, "providers"), (provided, call) ->
                readPreview(Native.previewDrivers(natives, provided, manifest, call)));
        } finally {
            io.github.bitwisecook.bigip.adaptor.Native.driversFree(natives);
        }
    }

    /** Copies a native preview, and frees it. */
    private static DriverPreview readPreview(long preview) {
        try {
            var steps = readSteps(preview);
            int size = Native.diagnosticCount(preview);
            var diagnostics = new ArrayList<ReadDiagnostic>(size);
            for (int index = 0; index < size; index++) {
                diagnostics.add(Native.diagnostic(preview, index));
            }
            return new DriverPreview(steps, diagnostics);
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
     * Examines each change of a fixture file and its inverse. It does not apply them.
     *
     * @param path path of the fixture
     * @return the result of the checks
     * @throws IOException if the file is not readable
     * @throws IllegalArgumentException if the fixture is not valid
     */
    public static Preflight preflight(Path path) throws IOException {
        return preflight(Files.readAllBytes(path));
    }

    /**
     * Examines each change of a fixture and its inverse. It does not apply them.
     *
     * @param document fixture in UTF-8 JSON
     * @return the result of the checks
     * @throws IllegalArgumentException if the fixture is not valid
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
     * Runs a deployment in memory, and its rollback after a failure.
     *
     * <p>Extract the Java SDK and save the example as {@code BigipEstate.java}. With
     * JDK 17 or newer, run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipEstate.java /path/to/checkout-rehearsal.json
     * }</pre>
     *
     * <img src="../../../../../../bindings/java/examples/estate.svg"
     *      alt="Java applies the LTM changes and compensates them when DNS publication is refused.">
     * To list the steps of a preview, put {@code --preview} before the path of the
     * fixture.
     * {@snippet file="estate/BigipEstate.java"}
     *
     * @param path path of the fixture
     * @return the result of the deployment. If the checks find a blocker, it has the mode
     *     {@code ROLLED_BACK}, a failure and no writes
     * @throws IOException if the file is not readable
     * @throws IllegalArgumentException if the fixture is not valid
     */
    public static Outcome rehearse(Path path) throws IOException {
        return rehearse(Files.readAllBytes(path));
    }

    /**
     * Runs a deployment in memory, and its rollback after a failure.
     *
     * @param document fixture in UTF-8 JSON
     * @return the result of the deployment. If the checks find a blocker, it has the mode
     *     {@code ROLLED_BACK}, a failure and no writes
     * @throws IllegalArgumentException if the fixture is not valid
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

    /**
     * Secrets that the agents of an estate must supply.
     * @param application application of the manifest
     * @param authorities secrets of each authority that uses one, by the name of the authority
     */
    public record Secrets(String application, Map<String, List<SecretToken>> authorities) {
        /** Keeps immutable copies of the lists. */
        public Secrets {
            var copy = new TreeMap<String, List<SecretToken>>();
            authorities.forEach((authority, tokens) -> copy.put(authority, List.copyOf(tokens)));
            authorities = Collections.unmodifiableSortedMap(copy);
        }
    }

    /**
     * Finds the secrets in an estate manifest.
     *
     * @param manifest path of the estate manifest
     * @return the secrets that the agent of each authority must supply
     * @throws IOException if the file is not readable
     * @throws IllegalArgumentException if the manifest is not valid
     * @see #secrets(byte[])
     */
    public static Secrets secrets(Path manifest) throws IOException {
        return secrets(Files.readAllBytes(manifest));
    }

    /**
     * Finds the secrets in an estate manifest. It does not connect to a device. Before a
     * deployment, use {@link SecretAgent#check} for each of them.
     *
     * @param manifest estate manifest in UTF-8 JSON
     * @return the secrets that the agent of each authority must supply
     * @throws IllegalArgumentException if the manifest is not valid
     */
    public static Secrets secrets(byte[] manifest) {
        var fields = Native.secrets(Objects.requireNonNull(manifest));
        var authorities = new TreeMap<String, List<SecretToken>>();
        for (int index = 1; index < fields.length; index += 4) {
            authorities.computeIfAbsent(NativeText.decode(fields[index]), name -> new ArrayList<>())
                .add(new SecretToken(NativeText.decode(fields[index + 1]), Native.optionalText(fields[index + 2]),
                    Native.optionalText(fields[index + 3])));
        }
        return new Secrets(NativeText.decode(fields[0]), authorities);
    }

    private record StepInfo(ObjectIdentity object, PreviewAction action, boolean activation,
                            int requiresCount, Optional<String> reason) {}
    private record Info(Mode mode, Optional<String> failure, int writes, int pending, int observations) {}

    private static final class Native {
        static { NativeLibrary.load(); }

        private static native long preview(byte[] document);
        private static native long previewDrivers(long drivers, long providers, byte[] manifest, long call);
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
        // The application, and then the authority, the secret, the source or null and the version
        // or null of each token.
        private static native byte[][] secrets(byte[] manifest);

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
