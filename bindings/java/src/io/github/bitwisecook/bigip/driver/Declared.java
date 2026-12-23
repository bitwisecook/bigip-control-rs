// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.function.Supplier;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.profile.ConnectionSample;

/**
 * Applications of the BIG-IP 21.1 Declarative API.
 *
 * <p>{@link #plan} compares two declarations and does not connect to a device.
 * {@link RestDriver#declaredApplications(io.github.bitwisecook.bigip.adaptor.Providers) RestDriver} reads the
 * applications and checks a
 * plan.
 *
 * {@snippet file="driver/BigipDeclared.java"}
 */
public final class Declared {
    private Declared() {}

    /**
     * One object of an application.
     * @param kind REST kind, such as {@code tm:ltm:pool}
     * @param properties JSON object with the {@code name} of the object, or its path below the application, and its
     *     other REST properties. A field for a secret, such as {@code password}, contains a
     *     token such as {@code {"secret": "name"}} and not a value.
     * @param settings JSON object with {@code fromData} or {@code serviceDiscovery}
     */
    public record Resource(String kind, String properties, Optional<String> settings) {
        /**
         * Makes an object without settings.
         * @param kind REST kind
         * @param properties JSON object
         */
        public Resource(String kind, String properties) { this(kind, properties, Optional.empty()); }
    }

    /**
     * All the objects of one application.
     * @param application path of the application, such as {@code /Common/shop}
     * @param resources objects, of which at least one is necessary
     * @param settings JSON object with other fields of the application
     */
    public record Declaration(String application, List<Resource> resources, Optional<String> settings) {
        /** Keeps an immutable copy of the objects. */
        public Declaration { resources = List.copyOf(resources); }

        /**
         * Makes a declaration without settings.
         * @param application path of the application
         * @param resources objects
         */
        public Declaration(String application, List<Resource> resources) {
            this(application, resources, Optional.empty());
        }

        private byte[][] encode() {
            var texts = new ArrayList<byte[]>(2 + 3 * resources.size());
            texts.add(NativeText.encode(application, "application"));
            texts.add(settings.map(value -> NativeText.encode(value, "settings")).orElse(null));
            for (var resource : resources) {
                texts.add(NativeText.encode(resource.kind, "resource kind"));
                texts.add(NativeText.encode(resource.properties, "resource properties"));
                texts.add(resource.settings.map(value -> NativeText.encode(value, "resource settings")).orElse(null));
            }
            return texts.toArray(byte[][]::new);
        }
    }

    /** Request that a plan makes. */
    public enum Action {
        /** Makes the application. */ CREATE,
        /** Replaces all the objects of the application. */ REPLACE,
        /** Deletes the application and its objects. */ DELETE,
        /** Sends no request. */ UNCHANGED
    }

    /** What a plan does to one object. */
    public enum ResourceAction {
        /** Makes the object. */ ADD,
        /** Changes some properties. */ UPDATE,
        /** Deletes the object. */ REMOVE,
        /** Changes nothing. */ KEEP
    }

    /** Why a plan cannot run now. */
    public enum BlockerReason {
        /** Another reason. See the message. */ OTHER,
        /** No test has proved a write on this device and build. */ UNQUALIFIED,
        /** The plan creates an application that exists. */ EXISTS,
        /** The plan changes or deletes an application that does not exist. */ ABSENT,
        /** The device would make the partition, and keep it after a deletion. */ MISSING_PARTITION,
        /** The application does not have an object of the previous declaration. */ MISSING_RESOURCE,
        /** An object uses a secret, and the driver cannot get its value. */ SECRET,
        /** The caller did not set {@code onlyWriter}. */ OTHER_WRITERS
    }

    /** Why a read did not confirm a declared property. */
    public enum Doubt {
        /** The read does not contain the property. The device ignores an unknown property. */ NOT_REPORTED,
        /** The read has a different value. */ DIFFERENT,
        /** The read has all the declared entries and also other entries. */ ADDITIONAL,
        /** The replacement omits the property, and the read has the previous value. */ KEPT
    }

    /**
     * Kind and name of an object in an application.
     * @param kind REST kind
     * @param name name, or the path below the application
     */
    public record Member(String kind, String name) {}

    /**
     * What a plan does to one object.
     * @param resource object
     * @param action what the plan does
     * @param properties names of the properties that an update changes
     */
    public record Change(Member resource, ResourceAction action, List<String> properties) {}

    /**
     * Difference between two declarations of one application. It does not prove that a device will
     * accept the desired declaration.
     */
    public static final class Plan {
        private final Optional<Declaration> previous;
        private final Optional<Declaration> desired;
        private final String application;
        private final Action action;
        private final List<Change> changes;

        private Plan(Optional<Declaration> previous, Optional<Declaration> desired) {
            this.previous = previous;
            this.desired = desired;
            var result = new Cursor(Native.plan(before(), after()));
            application = result.text();
            action = Action.values()[result.number() - 1];
            changes = result.list(() -> {
                var resource = result.member();
                var change = ResourceAction.values()[result.number() - 1];
                return new Change(resource, change, result.list(result::text));
            });
        }

        private byte[][] before() { return previous.map(Declaration::encode).orElse(null); }
        private byte[][] after() { return desired.map(Declaration::encode).orElse(null); }

        /**
         * Returns the path of the application.
         * @return the path
         */
        public String application() { return application; }

        /**
         * Returns the request that the plan makes.
         * @return the request
         */
        public Action action() { return action; }

        /**
         * Returns the desired objects in their order, and then the objects to remove.
         * @return the changes
         */
        public List<Change> changes() { return changes; }

        /**
         * Returns the previous declaration.
         * @return the declaration, or empty for a creation
         */
        public Optional<Declaration> previous() { return previous; }

        /**
         * Returns the desired declaration.
         * @return the declaration, or empty for a deletion
         */
        public Optional<Declaration> desired() { return desired; }

        /**
         * Returns the plan that goes back to the previous declaration.
         * @return the opposite plan
         * @throws DeclarationException if this plan deletes an application without resources,
         *     because the device cannot create it again
         */
        public Plan inverse() { return new Plan(desired, previous); }
    }

    /**
     * Paths of the applications, and the device that reported them.
     * @param device device that reported the applications
     * @param applications paths of the applications
     */
    public record Applications(ConnectionSample.Device device, List<String> applications) {}

    /**
     * Object that a device reports.
     * @param kind REST kind
     * @param path full path
     * @param properties JSON object, which includes defaults and read-only fields
     */
    public record ObservedResource(String kind, String path, String properties) {}

    /**
     * Application as a device reports it now. This is not the declaration that made it. It shows a
     * later change to an object, and can include objects that the device made.
     * @param application path of the application
     * @param resources objects
     * @param settings JSON object with the other fields
     * @param incomplete true if the device could not list the objects, and the driver read only the
     *     declared objects
     */
    public record ObservedApplication(String application, List<ObservedResource> resources, String settings,
        boolean incomplete) {}

    /**
     * Application, and the device that reported it.
     * @param device device that reported the application
     * @param application application, or empty if it does not exist
     */
    public record ApplicationRead(ConnectionSample.Device device, Optional<ObservedApplication> application) {}

    /**
     * Declared property that a read did not confirm.
     * @param resource object
     * @param property name of the property
     * @param doubt reason
     */
    public record Unconfirmed(Member resource, String property, Doubt doubt) {}

    /**
     * Difference between a declaration and what a device reports.
     * @param missing declared objects that the device does not report
     * @param unexpected reported objects that are not in the declaration
     * @param unconfirmed declared properties that the read did not confirm
     * @param incomplete true if the device could not list the objects. Then {@code unexpected} is
     *     empty, but other objects can exist
     */
    public record Comparison(List<Member> missing, List<Member> unexpected, List<Unconfirmed> unconfirmed,
        boolean incomplete) {
        /**
         * Returns true if the read confirmed all the declaration, and the device listed no other object.
         * @return true if there is no difference
         */
        public boolean isConfirmed() {
            return !incomplete && missing.isEmpty() && unexpected.isEmpty() && unconfirmed.isEmpty();
        }
    }

    /**
     * Why a plan cannot run now.
     * @param reason reason
     * @param message message for a person
     * @param partition partition, for MISSING_PARTITION
     * @param resource object, for MISSING_RESOURCE and SECRET
     */
    public record Blocker(BlockerReason reason, String message, Optional<String> partition,
                          Optional<Member> resource) {}

    /**
     * What prevents a plan on a device.
     * @param device device that the check read
     * @param blockers reasons, or empty if nothing prevents the plan
     * @param comparison previous declaration and current application, or empty if there is no
     *     previous declaration or the application does not exist
     */
    public record Check(ConnectionSample.Device device, List<Blocker> blockers, Optional<Comparison> comparison) {
        /**
         * Returns true if nothing prevents the plan.
         * @return true if there is no blocker
         */
        public boolean ready() { return blockers.isEmpty(); }
    }

    /**
     * Change that a device accepted. The device accepts a property that it does not know, so look at
     * the unconfirmed properties before you depend on a value.
     * @param device device that accepted the change
     * @param application path of the application
     * @param action request that the device accepted
     * @param comparison desired declaration and the application after the request, or empty after a
     *     deletion
     */
    public record Applied(ConnectionSample.Device device, String application, Action action,
                          Optional<Comparison> comparison) {}

    /** Why a declaration or a plan is not valid. */
    public enum DeclarationReason {
        /** Not a path of an application. */ PATH,
        /** Not a REST kind of a resource. */ KIND,
        /** A kind from a response. The field {@code declared} has the correct one. */ RESPONSE_KIND,
        /** The properties are not an object. */ PROPERTIES,
        /** The name is absent or has a path. */ NAME,
        /** Only the device sets the property. */ READ_ONLY,
        /** A resource has another partition. */ PARTITION,
        /** A field for a secret has a value and not a token. */ SECRET,
        /** Two resources have the same kind and name. */ DUPLICATE,
        /** A setting replaces a field of the declaration. */ SETTING,
        /** The plan has no declaration. */ NO_DECLARATION,
        /** The declarations are for different applications. */ APPLICATIONS,
        /** The declarations have different settings. */ SETTINGS,
        /** The plan creates an application without resources. */ NO_RESOURCES
    }

    /** Declaration or plan that is not valid. */
    public static final class DeclarationException extends IllegalArgumentException {
        /** Reason for the refusal. */
        private final DeclarationReason reason;
        /** Values that the reason refers to. */
        private final transient Map<String, String> fields;

        DeclarationException(String message, DeclarationReason reason, Map<String, String> fields) {
            super(message);
            this.reason = reason;
            this.fields = fields;
        }

        /**
         * Returns the reason.
         * @return the reason
         */
        public DeclarationReason reason() { return reason; }

        /**
         * Returns the values that the reason refers to, such as {@code kind}, {@code name} and
         * {@code property}. They never have the value of a secret.
         * @return the values by name
         */
        public Map<String, String> fields() { return fields; }
    }

    /** What a failed change did to the application. */
    public enum Outcome {
        /** Something prevented the plan, and no request was sent. */ BLOCKED,
        /** The device refused the change, and a read shows the same application. */ REFUSED,
        /** The application possibly changed. Read it before you do anything else. */ UNCERTAIN,
        /** The connection or a read failed before the change. */ NOT_SENT
    }

    /** How far the request of a change came. */
    public enum Delivery {
        /** The device did not get the request. */ NOT_SENT,
        /** The device possibly got the request. */ MAYBE_DELIVERED,
        /** The device answered. */ ANSWERED
    }

    /** Change that did not run, or with a result that is not known. */
    public static final class ApplyException extends RuntimeException {
        /** What the change did. */
        private final Outcome outcome;
        /** How far the request came. */
        private final Delivery delivery;
        /** Path of the application. */
        private final String application;
        /** Reasons that prevent the plan. */
        private final transient List<Blocker> blockers;
        /** Application after an uncertain change. */
        private final transient Optional<ObservedApplication> observed;

        ApplyException(String message, Outcome outcome, Delivery delivery, Cursor fields) {
            super(message);
            this.outcome = outcome;
            this.delivery = delivery;
            application = fields.text();
            blockers = fields.blockers();
            observed = fields.application();
        }

        /**
         * Returns what the change did to the application.
         * @return the outcome
         */
        public Outcome outcome() { return outcome; }

        /**
         * Returns how far the request came.
         * @return the delivery
         */
        public Delivery delivery() { return delivery; }

        /**
         * Returns the path of the application.
         * @return the path, or an empty string for {@link Outcome#NOT_SENT}
         */
        public String application() { return application; }

        /**
         * Returns the reasons that prevent the plan.
         * @return the reasons for {@link Outcome#BLOCKED}, or an empty list
         */
        public List<Blocker> blockers() { return blockers; }

        /**
         * Returns the application after an uncertain change.
         * @return the application, or empty if it does not exist or the read failed
         */
        public Optional<ObservedApplication> observed() { return observed; }
    }

    /**
     * Application from a saved response, and its difference from a declaration.
     * @param application application in the response
     * @param comparison declaration and application
     */
    public record ComparedApplication(ObservedApplication application, Comparison comparison) {}

    /** What goes wrong in a rehearsal. */
    public enum Fault {
        /** Nothing. */ NONE,
        /** The device refuses the change. */ REFUSE,
        /** The device makes the change, and its response does not arrive. */ LOSE_RESPONSE
    }

    /**
     * Compares a declaration with the JSON body of a response that you saved. It does not connect to
     * a device.
     * @param declaration declaration of the application
     * @param response JSON body
     * @return the application and its difference from the declaration
     * @throws IllegalArgumentException if the declaration is not valid, or the response is not for
     *     its application
     */
    public static ComparedApplication compare(Declaration declaration, String response) {
        var result = new Cursor(Native.compare(declaration.encode(), NativeText.encode(response, "response")));
        return new ComparedApplication(result.application().orElseThrow(), result.comparison().orElseThrow());
    }

    /**
     * Runs a plan on a device in memory that has the previous declaration of the plan.
     * @param plan plan to run
     * @return the change that the device accepted
     * @throws ApplyException if the check refuses the plan
     */
    public static Applied rehearse(Plan plan) {
        return rehearse(plan, plan.previous(), Fault.NONE);
    }

    /**
     * Runs a plan on a device in memory, with the requests and checks of a real one. It does not
     * connect to a device. The device accepts every declaration, so this does not prove that a
     * BIG-IP device does the same.
     * @param plan plan to run
     * @param current application on the device, or empty for the previous declaration of the plan
     * @param fault what goes wrong
     * @return the change that the device accepted
     * @throws ApplyException if the check refuses the plan, or because of the fault
     */
    public static Applied rehearse(Plan plan, Optional<Declaration> current, Fault fault) {
        return applied(Native.rehearse(plan.before(), plan.after(),
            current.map(Declaration::encode).orElse(null), fault.ordinal()));
    }

    private static Applied applied(NativeResult rows) {
        var result = new Cursor(rows);
        return new Applied(result.device(), result.text(), Action.values()[result.number() - 1], result.comparison());
    }

    /**
     * Plans a creation (no previous declaration), a replacement, or a deletion (no desired
     * declaration). It does not connect to a device.
     * @param previous declaration that made the application
     * @param desired declaration that you want
     * @return the plan
     * @throws DeclarationException if a declaration is not valid, if the two have different
     *     applications or settings, or if a new application has no resource
     * @throws IllegalArgumentException if a text is not valid JSON
     */
    public static Plan plan(Optional<Declaration> previous, Optional<Declaration> desired) {
        return new Plan(previous, desired);
    }

    static Applications list(long driver, long providers, long call) {
        var result = new Cursor(Native.list(driver, providers, call));
        return new Applications(result.device(), result.list(result::text));
    }

    static ApplicationRead read(long driver, long providers, String application, long call) {
        var result = new Cursor(Native.read(driver, providers, NativeText.encode(application, "application"), call));
        return new ApplicationRead(result.device(), result.application());
    }

    static Check check(long driver, long providers, Plan plan, long call) {
        var result = new Cursor(Native.check(driver, providers, plan.before(), plan.after(), call));
        return new Check(result.device(), result.blockers(), result.comparison());
    }

    private record NativeResult(byte[][] texts, int[] numbers) {}

    /** Reads the texts and the numbers of a result in the order in which declared.c wrote them. */
    private static final class Cursor {
        private final NativeResult result;
        private int nextText;
        private int nextNumber;

        Cursor(NativeResult result) { this.result = result; }

        String text() { return NativeText.decode(result.texts[nextText++]); }
        int number() { return result.numbers[nextNumber++]; }
        Member member() { return new Member(text(), text()); }
        ConnectionSample.Device device() { return new ConnectionSample.Device(text(), text(), text()); }

        <T> List<T> list(Supplier<T> row) {
            int count = number();
            var rows = new ArrayList<T>(count);
            for (int i = 0; i < count; ++i) rows.add(row.get());
            return List.copyOf(rows);
        }

        Optional<ObservedApplication> application() {
            if (number() == 0) return Optional.empty();
            var path = text();
            var settings = text();
            var incomplete = number() != 0;
            var resources = list(() -> new ObservedResource(text(), text(), text()));
            return Optional.of(new ObservedApplication(path, resources, settings, incomplete));
        }

        List<Blocker> blockers() {
            return list(() -> {
                var reason = BlockerReason.values()[number()];
                var message = text();
                var partition = text();
                var resource = member();
                var hasResource = reason == BlockerReason.MISSING_RESOURCE || reason == BlockerReason.SECRET;
                return new Blocker(reason, message,
                    reason == BlockerReason.MISSING_PARTITION ? Optional.of(partition) : Optional.empty(),
                    hasResource ? Optional.of(resource) : Optional.empty());
            });
        }

        Optional<Comparison> comparison() {
            if (number() == 0) return Optional.empty();
            var missing = list(this::member);
            var unexpected = list(this::member);
            var unconfirmed = list(() -> new Unconfirmed(member(), text(), Doubt.values()[number() - 1]));
            return Optional.of(new Comparison(missing, unexpected, unconfirmed, number() != 0));
        }
    }

    private static final class Native {
        static { NativeLibrary.load(); }

        private static native NativeResult plan(byte[][] previous, byte[][] desired);
        private static native NativeResult compare(byte[][] declaration, byte[] response);
        private static native NativeResult rehearse(byte[][] previous, byte[][] desired, byte[][] current, int fault);
        private static native NativeResult list(long driver, long providers, long call);
        private static native NativeResult read(long driver, long providers, byte[] application, long call);
        private static native NativeResult check(long driver, long providers, byte[][] previous, byte[][] desired,
                                                 long call);

        private static void fail(byte[] message) {
            throw new IllegalArgumentException(
                message == null ? "Cannot plan the BIG-IP application" : NativeText.decode(message));
        }

        private static void failRehearsal(byte[] message) { throw new IllegalStateException(text(message)); }

        private static void failDeclared(byte[] message, NativeResult rows) {
            var result = new Cursor(rows);
            int reason = result.number();
            var fields = new HashMap<String, String>();
            for (int i = result.number(); i > 0; --i) fields.put(result.text(), result.text());
            if (reason != 0) {
                throw new DeclarationException(text(message), DeclarationReason.values()[reason - 1], Map.copyOf(fields));
            }
            throw new ApplyException(text(message), Outcome.values()[result.number() - 1],
                Delivery.values()[result.number() - 1], result);
        }

        private static String text(byte[] message) {
            return message == null ? "The BIG-IP application request failed" : NativeText.decode(message);
        }
    }
}
