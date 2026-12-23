// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.application;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.model.ObjectIdentity;

/** Plans blue/green and canary releases. It does not connect to a device. */
public final class Application {
    private Application() {}

    /**
     * Target and its share of traffic.
     *
     * @param object traffic target
     * @param basisPoints share of traffic, where 10,000 is all the traffic
     */
    public record WeightedTarget(ObjectIdentity object, int basisPoints) {}

    /**
     * Change of traffic at one site.
     *
     * @param site site name
     * @param ingress listener whose traffic changes
     * @param before targets before the stage
     * @param after targets after the stage
     */
    public record TrafficAllocation(String site, ObjectIdentity ingress, List<WeightedTarget> before,
                                    List<WeightedTarget> after) {
        /** Keeps immutable copies of the lists. */
        public TrafficAllocation {
            before = List.copyOf(before);
            after = List.copyOf(after);
        }
    }

    /**
     * One step of a stage.
     *
     * @param object object to change
     * @param activation true if the step sends traffic to the object
     * @param prerequisites objects that must be ready first
     */
    public record EstateStep(ObjectIdentity object, boolean activation, List<ObjectIdentity> prerequisites) {
        /** Keeps an immutable copy of the prerequisites. */
        public EstateStep { prerequisites = List.copyOf(prerequisites); }
    }

    /**
     * One stage of a release plan.
     *
     * @param number number of the stage, where the first is 1
     * @param promotion true if the stage completes the change to green
     * @param estateRevision revision of the estate after the stage
     * @param allocations traffic changes, in site order
     * @param steps steps, in dependency order
     */
    public record ReleaseStage(int number, boolean promotion, String estateRevision,
                               List<TrafficAllocation> allocations, List<EstateStep> steps) {
        /** Keeps immutable copies of the lists. */
        public ReleaseStage {
            allocations = List.copyOf(allocations);
            steps = List.copyOf(steps);
        }
    }

    /**
     * Plan of a release.
     *
     * @param application application name
     * @param blueRevision revision that serves traffic before the release
     * @param greenRevision revision that serves traffic after the release
     * @param stages stages, in the order to run them
     */
    public record ReleasePlan(String application, String blueRevision, String greenRevision,
                              List<ReleaseStage> stages) {
        /** Keeps an immutable copy of the stages. */
        public ReleasePlan { stages = List.copyOf(stages); }
    }

    /**
     * Plans the stages of a release from a JSON document. It does not connect to a
     * device.
     *
     * <p>Extract the Java SDK and save the example as {@code BigipRollout.java}. With
     * JDK 17 or newer, run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipRollout.java /path/to/checkout-two-site-release.json
     * }</pre>
     *
     * <img src="../../../../../../bindings/java/examples/canary.svg"
     *      alt="Java plans an east canary followed by promotion at both sites.">
     * {@snippet file="orchestrator/BigipRollout.java"}
     *
     * @param path path of the release document
     * @return the plan
     * @throws IOException if the file is not readable
     * @throws IllegalArgumentException if the release is not valid
     */
    public static ReleasePlan plan(Path path) throws IOException {
        return plan(Files.readAllBytes(path));
    }

    /**
     * Plans the stages of a release from the bytes of a JSON document.
     *
     * @param document release document in UTF-8
     * @return the plan
     * @throws IllegalArgumentException if the release is not valid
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
        static { NativeLibrary.load(); }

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
