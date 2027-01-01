// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.io.IOException;
import java.io.OutputStream;
import java.time.Duration;
import java.util.Arrays;
import java.util.List;
import java.util.Optional;
import io.github.bitwisecook.bigip.model.Ref;
import io.github.bitwisecook.bigip.model.Target;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.model.TypedObject;

/**
 * Reads and changes objects of one authority. Use {@link Adaptor#device(String)} to select it.
 * More than one thread can use the device.
 *
 * <p>{@link #load(LoadOptions)} waits for the configured source and returns a {@link View}.
 * {@link AsyncAdaptor#device(String)} gives an {@link AsyncDevice}, whose
 * {@link AsyncDevice#load(LoadOptions) load} returns a {@link BigipFuture} for the same read.
 * Use {@link LoadOptions#follow(String...)} to include the objects reached by named links.
 * Neither load changes the device configuration.
 *
 * <p>A view captures the evidence of one load. Its lookups do not contact the source.
 * {@link View#observation(Key)} can return empty when the view has no evidence for the key.
 * When it returns an observation, {@link Observation#presence()} distinguishes
 * {@link Presence#UNKNOWN} from {@link Presence#ABSENT}. A saved file can omit fields or objects.
 * Use {@link Observation#field(String)} to inspect the available fields. A typed lookup can throw
 * {@link io.github.bitwisecook.bigip.errors.NotLoadedException} when the view has insufficient evidence.
 *
 * <p id="device-observation-diagram">
 * <a href="../../../../../../docs/design/object-model.html#observation-flow-diagram">
 * <img src="../../../../../../docs/guides/observation-flow.svg" alt="A source read returns evidence in a view">
 * </a></p>
 *
 * <p><a href="../../../../../../python-api/glossary.html#term-Observation">Observation</a> ·
 * <a href="../../../../../../python-api/glossary.html#term-View">View</a> ·
 * <a href="../../../../../../docs/design/api/adaptor.html#follow-a-read-from-driver-to-typed-view">Adaptor and typed observations</a></p>
 *
 * <h2 id="device-saved-listener-example">Read a listener from saved configuration</h2>
 * <p>This excerpt loads the virtual servers and follows their default pools, monitors and rules.
 * The <a href="../../../../../../bindings/java/docs/getting-started.html#read-a-saved-listener-and-tls-association">complete Java example</a>
 * uses the saved SCF. It shows the listener destination {@code 2001:db8::10%0.443} and default
 * pool {@code /Tenant/App/backend}.</p>
 *
 * {@snippet file="adaptor/BigipArchive.java" region="loadSavedListener"}
 */
public final class Device {
    private final AsyncDevice device;

    Device(AsyncDevice device) { this.device = device; }

    /** {@return the authority} */
    public String authority() { return device.authority(); }

    /**
     * Returns the key of an object. No I/O.
     *
     * @param kind catalogue kind, such as {@code ltm/pool}
     * @param path full name, such as {@code /Common/web}
     * @return the key
     * @throws io.github.bitwisecook.bigip.errors.InvalidException if the catalogue has no such kind
     */
    public Key key(String kind, String path) { return device.key(kind, path); }

    /**
     * Loads objects into a view.
     *
     * @param options what to read
     * @return the view
     */
    public View load(LoadOptions options) { return NativeCall.await(device.load(options)); }

    /**
     * Waits for a read which may reuse an earlier observation. A
     * {@link io.github.bitwisecook.bigip.driver.Driver#cached driver cache} can answer if
     * the evidence is younger than both limits. Use {@link #load(LoadOptions)} for fresh
     * evidence. Checked transaction reads stay fresh.
     *
     * @param options what to read
     * @param maxAge oldest allowed answer, rounded down to milliseconds
     * @return a view of the selected objects
     * @throws IllegalArgumentException if the maximum age is negative
     */
    public View loadKept(LoadOptions options, Duration maxAge) {
        return NativeCall.await(device.loadKept(options, maxAge));
    }

    /**
     * Loads every object of some classes.
     *
     * @param types classes, such as {@code Virtual.class}
     * @return the view
     */
    @SafeVarargs
    public final View load(Class<? extends TypedObject>... types) { return load(LoadOptions.of(types)); }

    /**
     * Loads every object of some kinds.
     *
     * @param kinds catalogue kinds
     * @return the view
     */
    public View load(String... kinds) { return load(LoadOptions.kinds(kinds)); }

    /**
     * Loads objects by key.
     *
     * @param keys keys
     * @return the view
     */
    public View load(Key... keys) { return load(LoadOptions.keys(List.of(keys))); }

    /**
     * Loads objects by their class and name.
     *
     * @param targets the objects, or their names, such as {@code Ref.to(Pool.class, "/Shop/web")}
     * @return the view
     */
    public View load(Target... targets) {
        return load(LoadOptions.keys(Arrays.stream(targets).map(Target::ref).toList()));
    }

    /**
     * Reads the name of each object of a class, without its settings. The device answers.
     *
     * @param <T> the class
     * @param type class, such as {@code Pool.class}
     * @return the names, in key order
     */
    public <T extends TypedObject> List<Ref<T>> names(Class<T> type) { return NativeCall.await(device.names(type)); }

    /**
     * Reads the key of each object of a kind, without its settings. The device answers.
     *
     * @param kind catalogue kind, such as {@code ltm/pool}
     * @return the keys, in key order
     */
    public List<Key> names(String kind) { return NativeCall.await(device.names(kind)); }

    /**
     * As {@link #names(Class)}, and permits kept answers by the rule of {@link #loadKept}.
     *
     * @param <T> the class
     * @param type class, such as {@code Pool.class}
     * @param maxAge oldest allowed answer, rounded down to milliseconds
     * @return the names, in key order
     * @throws IllegalArgumentException if the maximum age is negative
     */
    public <T extends TypedObject> List<Ref<T>> namesKept(Class<T> type, Duration maxAge) {
        return NativeCall.await(device.namesKept(type, maxAge));
    }

    /**
     * As {@link #names(String)}, and permits kept answers by the rule of {@link #loadKept}.
     *
     * @param kind catalogue kind, such as {@code ltm/pool}
     * @param maxAge oldest allowed answer, rounded down to milliseconds
     * @return the keys, in key order
     * @throws IllegalArgumentException if the maximum age is negative
     */
    public List<Key> namesKept(String kind, Duration maxAge) {
        return NativeCall.await(device.namesKept(kind, maxAge));
    }

    /**
     * Reads the copy that traffic uses in the place of a WAF policy or an access profile, after a change
     * through a copy.
     *
     * @param original the WAF policy or the access profile
     * @return the copy, or empty if traffic uses the object itself, or neither
     */
    public Optional<PresentCopy> presentCopy(Key original) { return NativeCall.await(device.presentCopy(original)); }

    /** {@return the status of each cache in the driver, an inner cache before the outer one. No I/O} */
    public List<CacheStatus> caches() { return device.caches(); }

    /** Empties each cache of the device, for example after a change in the Configuration utility. */
    public void clearCaches() { device.clearCaches(); }

    /**
     * Reads the version and the build. It is one small read, so it also shows if the device answers.
     *
     * @return the version and the build
     * @throws io.github.bitwisecook.bigip.errors.UnsupportedException for an archive
     */
    public DeviceIdentity identity() { return NativeCall.await(device.identity()); }

    /**
     * Streams a reviewed encrypted UCS into private staging and waits for its verified receipt.
     * Publish only after successfully closing the output. Discard staged bytes after failure.
     * @param request the reviewed archive and expected appliance
     * @param maxBytes the maximum bytes permitted for the transfer
     * @param staging the caller-owned output
     * @param timeout overall native deadline, or zero to use the configured transport limits
     * @return the verified receipt
     * @throws IOException if the staging output refused a write or flush
     */
    public EncryptedUcsReceipt downloadEncryptedUcs(EncryptedUcsRequest request, long maxBytes,
                                                    OutputStream staging, Duration timeout) throws IOException {
        return device.downloadEncryptedUcs(request, maxBytes, staging, timeout).await();
    }

    /**
     * Reads what the account of the first connection can see.
     *
     * @return the access, or empty for a device without an account, such as an archive
     */
    public Optional<AccountAccess> access() { return NativeCall.await(device.access()); }

    /**
     * Copies one original RRD image from a stable snapshot with a verified receipt.
     *
     * @param expected required physical source including boot identity
     * @param request fixed dataset and byte limit
     * @param provider a qualified provider tied to the same authenticated appliance
     * @return the verified archive and receipt
     */
    public RrdArchive rrdArchive(RrdArchive.Origin expected, RrdArchive.Request request,
                                 RrdArchive.Provider provider) {
        return NativeCall.await(device.rrdArchive(expected, request, provider),
            "The original RRD copy was cancelled");
    }

    /**
     * Reads statistics joined to a loaded view of this device.
     *
     * @param view view returned by a load of this device
     * @param kind catalogue kind, such as {@code ltm/virtual}
     * @return the JSON facet with exact numeric values and diagnostics for unmatched or refused rows
     * @throws IllegalArgumentException if the view was constructed without a native load
     */
    public String statistics(View view, String kind) { return NativeCall.await(device.statistics(view, kind)); }

    /**
     * Counts scoped persistence records through the protected tmsh driver.
     * @param query exact selector for the count
     * @return a fresh scoped count from the verified device
     * @throws io.github.bitwisecook.bigip.errors.IntegrityException if the reply is incomplete
     */
    public PersistenceCount persistenceCount(PersistenceQuery query) {
        return NativeCall.await(device.persistenceCount(query));
    }

    /** {@return a new transaction with a new request ID. No I/O} */
    public Transaction transaction() { return new Transaction(device, device.open(null)); }

    /**
     * Returns a new transaction. No I/O.
     *
     * @param requestId request ID. A second submit with the same ID finds the same run
     * @return the transaction
     */
    public Transaction transaction(String requestId) {
        return new Transaction(device, device.open(io.github.bitwisecook.bigip.NativeText.encode(requestId,
            "request ID")));
    }

    /**
     * Records ownership claims of existing objects, with no change to their fields: the live
     * revision, the managed fields, the actor and the approval. All claims are written, or none.
     * A claim of another owner blocks the changes of each other transaction.
     *
     * @param keys keys of the objects
     * @param adoption owner, managed fields, actor, approval, and the view of the review
     * @return the claims, one for each key
     * @throws io.github.bitwisecook.bigip.errors.NotFoundException {@code bigip.adopt.absent} if an
     *     object is not present
     * @throws io.github.bitwisecook.bigip.errors.StaleException {@code bigip.adopt.changed} if an
     *     object changed since the expected view
     * @throws io.github.bitwisecook.bigip.errors.ConflictException {@code bigip.ownership.other} if
     *     another owner claims an object
     */
    public List<Claim> adopt(List<Key> keys, Adoption adoption) { return NativeCall.await(device.adopt(keys, adoption)); }

    /**
     * Returns the ownership claim of each key. Reads the journal only.
     *
     * @param keys keys of the objects
     * @return the claim of each key, or empty if its object has none
     */
    public List<Optional<Claim>> claims(List<Key> keys) { return device.claims(keys); }

    /**
     * Ends the management of objects by their owner, and leaves the objects in place. Reads and
     * writes the journal only.
     *
     * @param keys keys of the objects
     * @param owner owner of the claims
     * @param actor who relinquishes
     * @param approval approval, such as a change ticket
     * @return the claims that ended, one for each key
     * @throws io.github.bitwisecook.bigip.errors.NotFoundException {@code bigip.ownership.none} if an
     *     object has no claim
     * @throws io.github.bitwisecook.bigip.errors.ConflictException {@code bigip.ownership.other} if
     *     another owner claims an object, or {@code bigip.ownership.active} while a run that is not
     *     final changes one
     */
    public List<Claim> relinquish(List<Key> keys, String owner, String actor, String approval) {
        return device.relinquish(keys, owner, actor, approval);
    }

    /**
     * {@return the installed DO extension}
     * @see AsyncDevice#onboardingExtension()
     */
    public OnboardingExtension onboardingExtension() {
        return NativeCall.await(device.onboardingExtension());
    }

    /**
     * Reads the possible scope of a DO deployment. Does not submit a task.
     *
     * @param document the desired DO declaration as JSON
     * @return the scope report without declaration values
     * @see AsyncDevice#onboardingPreview(String)
     */
    public OnboardingPreview onboardingPreview(String document) {
        return NativeCall.await(device.onboardingPreview(document));
    }

    /**
     * Compares native fields set by a DO declaration with fresh observations.
     *
     * @param document the desired DO declaration as JSON
     * @return the comparison without secret values
     * @see AsyncDevice#onboardingChanges(String)
     */
    public OnboardingChanges onboardingChanges(String document) {
        return NativeCall.await(device.onboardingChanges(document));
    }

    /**
     * Reads one DO task on this device.
     *
     * @param id task UUID
     * @return the task observation
     * @see AsyncDevice#onboardingTask(String)
     */
    public OnboardingTask onboardingTask(String id) { return NativeCall.await(device.onboardingTask(id)); }

    /**
     * Drafts a DO deployment. No I/O. Use {@link #onboardingPreview} to review the scope first.
     *
     * @param reviewed the reviewed DO declaration as JSON
     * @param document a token for the exact version of the declaration to send
     * @param requestId the durable request ID, or null to allocate one
     * @return the checked deployment transaction
     * @see AsyncDevice#onboardingDeployment(String, SecretToken, String)
     */
    public Transaction onboardingDeployment(String reviewed, SecretToken document, String requestId) {
        return new Transaction(device, device.onboardingNative(reviewed, document, requestId));
    }

    /**
     * Drafts a Declarative API workload from JSON. No I/O.
     *
     * @param document the desired declaration
     * @param owner the workload owner
     * @param requestId the durable request ID, or null to allocate one
     * @return the workload transaction
     */
    public Transaction declaredWorkload(String document, String owner, String requestId) {
        return new Transaction(device, device.declaredNative(document, owner, requestId));
    }

    /**
     * Plans the deployment of one tenant of an AS3 declaration. AS3 owns the full partition of the
     * tenant, and deletes each object that is there and not in the declaration. Call
     * {@link Transaction#compare} before the preview or the commit. No I/O.
     *
     * @param declaration the declaration in JSON, with a token in place of each secret, such as
     *     {@code {"secret": "probe", "version": "1"}}
     * @param tenant the tenant
     * @param owner the workload owner
     * @param requestId the durable request ID, or null to allocate one
     * @return the transaction
     */
    public Transaction as3Workload(String declaration, String tenant, String owner, String requestId) {
        return new Transaction(device, device.as3Native(declaration, tenant, owner, requestId));
    }

    /**
     * Plans the removal of an AS3 tenant with each object in its partition. No I/O.
     *
     * @param tenant the tenant
     * @param owner the workload owner
     * @param requestId the durable request ID, or null to allocate one
     * @return the transaction
     */
    public Transaction as3Retirement(String tenant, String owner, String requestId) {
        return new Transaction(device, device.as3RetirementNative(tenant, owner, requestId));
    }

    /**
     * Renders a template of FAST on the device. FAST makes no application, and gets a marker in place
     * of each secret.
     *
     * @param request the request in JSON, with {@code name} and {@code parameters}
     * @return the application
     */
    public FastApplication fastRender(String request) { return NativeCall.await(device.fastRender(request)); }

    /**
     * Plans the deployment of an application that FAST rendered. AS3 deploys it with the other
     * applications of the tenant, as the device has them. No I/O.
     *
     * @param application the application, from {@link #fastRender}
     * @param owner the workload owner
     * @param requestId the durable request ID, or null to allocate one
     * @return the transaction
     */
    public Transaction fastWorkload(FastApplication application, String owner, String requestId) {
        return new Transaction(device, device.fastNative(application, owner, requestId));
    }

    /**
     * Plans the removal of one application of FAST. The others of the tenant stay. The last one goes
     * with {@link #as3Retirement}. No I/O.
     *
     * @param tenant the tenant
     * @param application the name of the application
     * @param owner the workload owner
     * @param requestId the durable request ID, or null to allocate one
     * @return the transaction
     */
    public Transaction fastRetirement(String tenant, String application, String owner, String requestId) {
        return new Transaction(device, device.fastRetirementNative(tenant, application, owner, requestId));
    }

    /**
     * Returns a transaction from the stored form of a preview. Qualify reads again.
     *
     * @param stored stored form, from {@link Draft#stored}
     * @return the transaction
     */
    public Transaction restore(String stored) { return new Transaction(device, device.restoreNative(stored)); }
}
