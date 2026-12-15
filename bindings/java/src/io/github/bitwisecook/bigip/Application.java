// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Objects;
import java.util.Optional;

/** Offline blue/green and canary planning over the native BIG-IP estate planner. */
public final class Application {
    private Application() {}

    /** Kinds that can appear in a planned configuration change. */
    public enum ObjectKind {
        /** LTM virtual server. */ VIRTUAL_SERVER,
        /** LTM pool. */ POOL,
        /** LTM monitor. */ MONITOR,
        /** iRule. */ RULE,
        /** BIG-IP DNS pool. */ DNS_POOL,
        /** BIG-IP DNS Wide IP. */ WIDE_IP,
        /** BIG-IP DNS virtual server member. */ DNS_SERVER_VIRTUAL,
        /** LTM profile. */ PROFILE,
        /** Firewall policy. */ FIREWALL_POLICY,
        /** Advanced WAF policy. */ WAF_POLICY;

        private static final ObjectKind[] BY_CODE = values();

        private static ObjectKind fromNative(int code) {
            if (code < 1 || code > BY_CODE.length) throw new IllegalStateException("Unknown native object kind");
            return BY_CODE[code - 1];
        }
    }

    /**
     * An object within a configuration authority.
     *
     * @param authority configuration authority
     * @param partition partition recorded by the authority
     * @param kind managed object kind
     * @param name original object name, qualified when available
     */
    public record ObjectIdentity(String authority, String partition, ObjectKind kind, String name) {
        private static ObjectIdentity fromNative(byte[] authority, byte[] partition, int kind, byte[] name) {
            return new ObjectIdentity(NativeText.decode(authority), NativeText.decode(partition),
                ObjectKind.fromNative(kind), NativeText.decode(name));
        }

        /**
         * Navigate the original name if it is qualified in the recorded partition.
         *
         * @return the qualified path or an empty result for authority-only names
         */
        public Optional<ObjectPath> path() {
            if (!name.startsWith("/")) return Optional.empty();
            var components = name.substring(1).split("/", -1);
            if (components.length < 2 || !components[0].equals(partition) ||
                Arrays.stream(components).anyMatch(part -> part.isEmpty() || part.equals(".") || part.equals(".."))) {
                return Optional.empty();
            }
            return Optional.of(new ObjectPath(partition, Arrays.asList(components).subList(1, components.length - 1),
                components[components.length - 1]));
        }
    }

    /**
     * A qualified administrative path and its components.
     *
     * @param partition leading partition
     * @param folders folders below the partition
     * @param name leaf name
     */
    public record ObjectPath(String partition, List<String> folders, String name) {
        /** Create a path and copy its folder list. */
        public ObjectPath { folders = List.copyOf(folders); }

        /** @return the fully qualified path */
        @Override public String toString() {
            return "/" + partition + "/" + (folders.isEmpty() ? "" : String.join("/", folders) + "/") + name;
        }
    }

    /**
     * A native traffic target and its allocated weight.
     *
     * @param object candidate object identity
     * @param basisPoints share of traffic on a scale of zero to 10,000
     */
    public record WeightedTarget(ObjectIdentity object, int basisPoints) {}

    /**
     * The before and after weights for the listener at one site.
     *
     * @param site site identifier
     * @param ingress listener identity
     * @param before weights before the stage
     * @param after proposed weights
     */
    public record TrafficAllocation(String site, ObjectIdentity ingress, List<WeightedTarget> before,
                                    List<WeightedTarget> after) {
        /** Create an allocation and copy the target lists. */
        public TrafficAllocation {
            before = List.copyOf(before);
            after = List.copyOf(after);
        }
    }

    /**
     * An estate operation and the objects that must be ready first.
     *
     * @param object object to prepare or activate
     * @param activation whether this step activates traffic
     * @param prerequisites dependency identities
     */
    public record EstateStep(ObjectIdentity object, boolean activation, List<ObjectIdentity> prerequisites) {
        /** Create a step and copy its prerequisites. */
        public EstateStep { prerequisites = List.copyOf(prerequisites); }
    }

    /**
     * One stage of a release.
     *
     * @param number one-based stage number
     * @param promotion whether this stage completes promotion
     * @param estateRevision revision for this stage
     * @param allocations changed allocations in site order
     * @param steps estate operations in dependency order
     */
    public record ReleaseStage(int number, boolean promotion, String estateRevision,
                               List<TrafficAllocation> allocations, List<EstateStep> steps) {
        /** Create a stage with immutable collections. */
        public ReleaseStage {
            allocations = List.copyOf(allocations);
            steps = List.copyOf(steps);
        }
    }

    /**
     * An immutable sequence of offline release stages.
     *
     * @param application application name
     * @param blueRevision original release revision
     * @param greenRevision candidate release revision
     * @param stages stages in execution order
     */
    public record ReleasePlan(String application, String blueRevision, String greenRevision,
                              List<ReleaseStage> stages) {
        /** Create a plan and copy its stages. */
        public ReleasePlan { stages = List.copyOf(stages); }
    }

    /**
     * Read a UTF-8 release document and plan every stage offline. Extract
     * the Java SDK and save the complete example below as {@code BigipRollout.java}.
     * With JDK 17 or newer, run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages      *   -cp packages/bigip-control-0.1.0.jar BigipRollout.java /path/to/checkout-two-site-release.json
     * }</pre>
     *
     * <img src="../../../../../bindings/java/examples/canary.svg"
     *      alt="Java plans an east canary followed by promotion at both sites.">
     * {@snippet file="BigipRollout.java"}
     *
     * @param path path to the release document
     * @return the planned changes and traffic allocations
     * @throws IOException if the document cannot be read
     * @throws IllegalArgumentException if the release is invalid
     */
    public static ReleasePlan plan(Path path) throws IOException {
        return plan(Files.readAllBytes(path));
    }

    /**
     * Plan a release from the bytes of a UTF-8 document.
     *
     * @param document release document bytes
     * @return an owned Java value containing the plan
     * @throws IllegalArgumentException if the release is invalid
     */
    public static ReleasePlan plan(byte[] document) {
        long handle = Native.open(Objects.requireNonNull(document));
        try {
            var info = Native.info(handle);
            var stages = new ArrayList<ReleaseStage>(info.stageCount());
            for (int index = 0; index < info.stageCount(); index++) stages.add(stage(handle, index));
            return new ReleasePlan(info.application(), info.blueRevision(), info.greenRevision(), stages);
        } finally {
            Native.free(handle);
        }
    }

    private static ReleaseStage stage(long handle, int index) {
        var info = Native.stage(handle, index);
        var allocations = new ArrayList<TrafficAllocation>(info.allocationCount());
        var steps = new ArrayList<EstateStep>(info.stepCount());
        for (int offset = 0; offset < info.allocationCount(); offset++) {
            var allocation = Native.allocation(handle, index, offset);
            allocations.add(new TrafficAllocation(allocation.site(), allocation.ingress(),
                targets(handle, index, offset, false, allocation.beforeCount()),
                targets(handle, index, offset, true, allocation.afterCount())));
        }
        for (int offset = 0; offset < info.stepCount(); offset++) {
            var step = Native.step(handle, index, offset);
            var prerequisites = new ArrayList<ObjectIdentity>(step.requiresCount());
            for (int dependency = 0; dependency < step.requiresCount(); dependency++) {
                prerequisites.add(Native.dependency(handle, index, offset, dependency));
            }
            steps.add(new EstateStep(step.object(), step.activation(), prerequisites));
        }
        return new ReleaseStage(info.number(), info.promotion(), info.estateRevision(), allocations, steps);
    }

    private static List<WeightedTarget> targets(long handle, int stage, int allocation, boolean after, int count) {
        var targets = new ArrayList<WeightedTarget>(count);
        for (int index = 0; index < count; index++) targets.add(Native.target(handle, stage, allocation, after, index));
        return targets;
    }

    private record PlanInfo(String application, String blueRevision, String greenRevision, int stageCount) {}
    private record StageInfo(int number, boolean promotion, String estateRevision, int allocationCount, int stepCount) {}
    private record AllocationInfo(String site, ObjectIdentity ingress, int beforeCount, int afterCount) {}
    private record StepInfo(ObjectIdentity object, boolean activation, int requiresCount) {}

    private static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private static native long open(byte[] document);
        private static native void free(long plan);
        private static native PlanInfo info(long plan);
        private static native StageInfo stage(long plan, int index);
        private static native AllocationInfo allocation(long plan, int stage, int allocation);
        private static native WeightedTarget target(long plan, int stage, int allocation, boolean after, int index);
        private static native StepInfo step(long plan, int stage, int index);
        private static native ObjectIdentity dependency(long plan, int stage, int step, int index);

        private static void fail(byte[] message) {
            throw new IllegalArgumentException(message == null ? "Cannot plan BIG-IP release" : NativeText.decode(message));
        }

        private static PlanInfo planInfo(byte[] application, byte[] blue, byte[] green, int stages) {
            return new PlanInfo(NativeText.decode(application), NativeText.decode(blue), NativeText.decode(green), stages);
        }

        private static StageInfo stageInfo(int number, boolean promotion, byte[] revision, int allocations, int steps) {
            return new StageInfo(number, promotion, NativeText.decode(revision), allocations, steps);
        }

        private static AllocationInfo allocationInfo(byte[] site, ObjectIdentity ingress, int before, int after) {
            return new AllocationInfo(NativeText.decode(site), ingress, before, after);
        }
    }
}
