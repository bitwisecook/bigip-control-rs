// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.io.OutputStream;
import java.lang.ref.Cleaner;
import java.lang.ref.Reference;
import java.time.Duration;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.OptionalInt;
import java.util.concurrent.Executor;
import java.util.function.Function;
import java.util.stream.IntStream;
import io.github.bitwisecook.bigip.Json;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.model.Kinds;
import io.github.bitwisecook.bigip.model.Ref;
import io.github.bitwisecook.bigip.model.Target;
import io.github.bitwisecook.bigip.model.TypedObject;
import io.github.bitwisecook.bigip.secret.SecretToken;

/**
 * The async form of {@link Device}. {@link #key} and {@link #transaction} do no I/O, so they are
 * sync. More than one thread can use a device.
 */
public final class AsyncDevice {
    final NativeMemory handle;
    private final Cleaner.Cleanable cleanable;
    private final String authority;
    final Executor executor;

    AsyncDevice(long pointer, String authority, Executor executor) {
        handle = new NativeMemory("device", pointer, Native::deviceFree);
        cleanable = NativeMemory.own(this, handle);
        this.authority = authority;
        this.executor = executor;
    }

    /** {@return the authority} */
    public String authority() { return authority; }

    /**
     * Returns the key of an object. No I/O.
     *
     * @param kind catalogue kind, such as {@code ltm/pool}
     * @param path full name, such as {@code /Common/web}
     * @return the key
     * @throws io.github.bitwisecook.bigip.errors.InvalidException if the catalogue has no such kind
     */
    public Key key(String kind, String path) {
        byte[][] texts = {NativeText.encode(kind, "kind"), NativeText.encode(path, "path")};
        var parts = handle.use(pointer -> Native.deviceKey(pointer, texts));
        return new Key(FromNative.text(parts[0]), FromNative.text(parts[1]));
    }

    /**
     * Starts the read and returns a future for the same snapshot as {@link Device#load(LoadOptions)}.
     * The future completes with the view or reports a read failure. Use a dependent stage to inspect
     * the view without blocking the caller. Reuse the load options from the
     * <a href="Device.html#device-saved-listener-example">saved-listener example</a>.
     *
     * {@snippet :
     * var pending = asyncDevice.load(options); // @link substring="load" target="#load(LoadOptions)"
     * var listener = pending.thenApply(view ->
     *     view.get(Virtual.class, "/Tenant/App/checkout")); // @link substring="get" target="View#get(Class,String)"
     * }
     *
     * @param options what to read and the links to follow
     * @return a future for the view
     */
    public BigipFuture<View> load(LoadOptions options) { return read(options, 0); }

    /**
     * Starts a read that may use earlier evidence from a cached driver. The future has the
     * same wait and cancellation behaviour as {@link #load(LoadOptions)}.
     * Use {@link #load(LoadOptions)} to require fresh evidence.
     *
     * @param options what to read
     * @param maxAge oldest allowed answer, rounded down to milliseconds
     * @return a future for the view
     * @throws IllegalArgumentException if the maximum age is negative
     */
    public BigipFuture<View> loadKept(LoadOptions options, Duration maxAge) {
        if (maxAge.isNegative()) throw new IllegalArgumentException("Maximum age cannot be negative");
        return read(options, maxAge.toMillis());
    }

    private BigipFuture<View> read(LoadOptions options, long maxAgeMillis) {
        Objects.requireNonNull(options, "options");
        var kinds = ToNative.texts(options.kinds(), "kind");
        var texts = ToNative.keys(options.keys());
        var follow = ToNative.texts(options.follow(), "link path");
        boolean whole = options.whole(), partial = options.partial();
        return NativeCall.start(executor, call -> FromNative.ownedView(
            handle.use(pointer -> maxAgeMillis == 0
                ? Native.deviceLoad(pointer, kinds, texts, follow, whole, partial, call)
                : Native.deviceLoadKept(pointer, kinds, texts, follow, whole, partial, maxAgeMillis, call))));
    }

    /**
     * Loads every object of some classes.
     *
     * @param types classes, such as {@code Virtual.class}
     * @return the view
     */
    @SafeVarargs
    public final BigipFuture<View> load(Class<? extends TypedObject>... types) { return load(LoadOptions.of(types)); }

    /**
     * Loads every object of some kinds.
     *
     * @param kinds catalogue kinds
     * @return the view
     */
    public BigipFuture<View> load(String... kinds) { return load(LoadOptions.kinds(kinds)); }

    /**
     * Loads objects by key.
     *
     * @param keys keys
     * @return the view
     */
    public BigipFuture<View> load(Key... keys) { return load(LoadOptions.keys(List.of(keys))); }

    /**
     * Loads objects by their class and name.
     *
     * @param targets the objects, or their names, such as {@code Ref.to(Pool.class, "/Shop/web")}
     * @return the view
     */
    public BigipFuture<View> load(Target... targets) {
        return load(LoadOptions.keys(Arrays.stream(targets).map(Target::ref).toList()));
    }

    /**
     * Reads the name of each object of a class, without its settings. The device answers.
     *
     * @param <T> the class
     * @param type class, such as {@code Pool.class}
     * @return the names, in key order
     */
    public <T extends TypedObject> BigipFuture<List<Ref<T>>> names(Class<T> type) {
        return names(Kinds.of(type), 0, Ref<T>::new);
    }

    /**
     * Reads the key of each object of a kind, without its settings. The device answers.
     *
     * @param kind catalogue kind, such as {@code ltm/pool}
     * @return the keys, in key order
     */
    public BigipFuture<List<Key>> names(String kind) { return names(kind, 0, Function.identity()); }

    /**
     * As {@link #names(Class)}, and permits kept answers by the rule of {@link #loadKept}.
     *
     * @param <T> the class
     * @param type class, such as {@code Pool.class}
     * @param maxAge oldest allowed answer, rounded down to milliseconds
     * @return the names, in key order
     * @throws IllegalArgumentException if the maximum age is negative
     */
    public <T extends TypedObject> BigipFuture<List<Ref<T>>> namesKept(Class<T> type, Duration maxAge) {
        return names(Kinds.of(type), milliseconds(maxAge), Ref<T>::new);
    }

    /**
     * As {@link #names(String)}, and permits kept answers by the rule of {@link #loadKept}.
     *
     * @param kind catalogue kind, such as {@code ltm/pool}
     * @param maxAge oldest allowed answer, rounded down to milliseconds
     * @return the keys, in key order
     * @throws IllegalArgumentException if the maximum age is negative
     */
    public BigipFuture<List<Key>> namesKept(String kind, Duration maxAge) {
        return names(kind, milliseconds(maxAge), Function.identity());
    }

    private static long milliseconds(Duration maxAge) {
        if (maxAge.isNegative()) throw new IllegalArgumentException("Maximum age cannot be negative");
        return maxAge.toMillis();
    }

    private <T> BigipFuture<List<T>> names(String kind, long maxAgeMillis, Function<Key, T> make) {
        var text = NativeText.encode(kind, "kind");
        return NativeCall.start(executor, call -> {
            try {
                Object[] keys = handle.use(pointer -> Native.deviceNames(pointer, text, maxAgeMillis, call));
                return Arrays.stream(keys).map(FromNative::key).map(make).toList();
            } finally {
                Reference.reachabilityFence(this);
            }
        });
    }

    /**
     * Reads the copy that traffic uses in the place of a WAF policy or an access profile, after a change
     * through a copy.
     *
     * @param original the WAF policy or the access profile
     * @return the copy, or empty if traffic uses the object itself, or neither
     */
    public BigipFuture<Optional<PresentCopy>> presentCopy(Key original) {
        var texts = ToNative.key(original);
        return NativeCall.start(executor, call -> {
            try {
                Object[] copy = handle.use(pointer -> Native.devicePresentCopy(pointer, texts, call));
                return Optional.ofNullable(copy)
                    .map(parts -> new PresentCopy(FromNative.key(parts[0]), FromNative.text(parts[1])));
            } finally {
                Reference.reachabilityFence(this);
            }
        });
    }

    /** {@return the status of each cache in the driver, an inner cache before the outer one. No I/O} */
    public List<CacheStatus> caches() {
        var numbers = handle.use(Native::deviceCaches);
        return IntStream.range(0, numbers.length / 5).map(i -> 5 * i).mapToObj(i ->
            new CacheStatus(numbers[i], numbers[i + 1], numbers[i + 2], numbers[i + 3], numbers[i + 4])).toList();
    }

    /** Empties each cache of the device, for example after a change in the Configuration utility. */
    public void clearCaches() {
        handle.use(pointer -> {
            Native.deviceClearCaches(pointer);
            return null;
        });
    }

    @FunctionalInterface
    private interface Report {
        byte[] read(long device, long call);
    }

    /** Reads a JSON object, or {@code null}, of the device. */
    private <T> BigipFuture<T> report(Report report, Function<Map<?, ?>, T> make) {
        return reportText(report, json -> make.apply((Map<?, ?>) Json.read(json)));
    }

    private <T> BigipFuture<T> reportText(Report report, Function<String, T> make) {
        return NativeCall.start(executor, call -> {
            try {
                return make.apply(NativeText.decode(handle.use(pointer -> report.read(pointer, call))));
            } finally {
                Reference.reachabilityFence(this);
            }
        });
    }

    /**
     * Reads the version and the build. It is one small read, so it also shows if the device answers.
     *
     * @return the version and the build. An archive gives an
     *     {@link io.github.bitwisecook.bigip.errors.UnsupportedException}
     */
    public BigipFuture<DeviceIdentity> identity() {
        return report(Native::deviceIdentity, fields ->
            new DeviceIdentity((String) fields.get("version"), (String) fields.get("build")));
    }

    /**
     * Streams an existing encrypted UCS into caller-owned private staging on the verified REST member.
     * The SDK flushes the output before returning a receipt. Close it successfully before publishing.
     * Discard staged bytes after a failure, once the completion stage has settled.
     * @param request the reviewed archive and expected appliance
     * @param maxBytes the maximum bytes permitted for the transfer
     * @param staging the output, kept exclusively for this transfer until completion
     * @param timeout overall native deadline, or zero to use the configured transport limits
     * @return the staged transfer and its cancellation control
     */
    public UcsDownload downloadEncryptedUcs(EncryptedUcsRequest request, long maxBytes,
                                           OutputStream staging, Duration timeout) {
        Objects.requireNonNull(staging, "staging");
        if (maxBytes < 0) throw new IllegalArgumentException("The UCS byte limit cannot be negative");
        byte[][] texts = {
            NativeText.encode(request.member(), "member"),
            NativeText.encode(request.software().version(), "version"),
            NativeText.encode(request.software().build(), "build"),
            NativeText.encode(request.name(), "UCS name"),
            NativeText.encode(request.sha256(), "UCS digest"),
        };
        return NativeCall.startUcs(executor, timeout, call -> {
            try {
                var receipt = handle.use(pointer -> Native.deviceDownloadEncryptedUcs(
                    pointer, texts, request.size(), maxBytes, staging, call));
                return new EncryptedUcsReceipt(FromNative.text(receipt[0]),
                    new DeviceIdentity(FromNative.text(receipt[1]), FromNative.text(receipt[2])),
                    (long) receipt[3], FromNative.text(receipt[4]));
            } finally {
                Reference.reachabilityFence(this);
            }
        });
    }

    /**
     * Reads what the account of the first connection can see.
     *
     * @return the access, or empty for a device without an account, such as an archive
     */
    public BigipFuture<Optional<AccountAccess>> access() {
        return report(Native::deviceAccess, fields -> Optional.ofNullable(fields).map(access -> {
            var roles = new LinkedHashMap<String, String>();
            ((Map<?, ?>) access.get("roles")).forEach((partition, role) -> roles.put((String) partition, (String) role));
            return new AccountAccess((String) access.get("account"), (String) access.get("shell"), roles,
                (Boolean) access.get("sees_all_partitions"));
        }));
    }

    /**
     * Copies one original RRD image using the qualified provider on a native-call worker.
     * Cancelling the future stops further copy admission. Provider I/O must have finite deadlines.
     *
     * @param expected required physical source including boot identity
     * @param request fixed dataset and byte limit
     * @param provider a stable snapshot provider tied to the same authenticated appliance
     * @return a future for the verified archive and receipt
     */
    public BigipFuture<RrdArchive> rrdArchive(RrdArchive.Origin expected, RrdArchive.Request request,
                                            RrdArchive.Provider provider) {
        var bridge = new RrdArchive.Bridge(provider, request);
        var origin = expected.encode();
        return NativeCall.start(executor, call -> {
            try {
                return new RrdArchive(handle.use(pointer -> Native.deviceRrdArchive(pointer, origin,
                    RrdArchive.datasetCode(request.dataset()), request.maxBytes(), bridge, call)));
            } catch (RuntimeException refused) {
                throw bridge.withCause(refused);
            } finally {
                Reference.reachabilityFence(this);
            }
        });
    }

    /**
     * Reads statistics joined to a loaded view of this device.
     *
     * @param view view returned by a load of this device
     * @param kind catalogue kind, such as {@code ltm/virtual}
     * @return the JSON facet with exact numeric values and diagnostics for unmatched or refused rows
     * @throws IllegalArgumentException if the view was constructed without a native load
     */
    public BigipFuture<String> statistics(View view, String kind) {
        Objects.requireNonNull(view, "view");
        if (view.handle == null) throw new IllegalArgumentException("The statistics view is not from a load");
        var kindText = NativeText.encode(kind, "kind");
        return NativeCall.start(executor, call -> {
            try {
                return NativeText.decode(handle.use(pointer -> view.handle.use(nativeView ->
                    Native.deviceStatistics(pointer, nativeView, kindText, call))));
            } finally {
                Reference.reachabilityFence(view);
                Reference.reachabilityFence(this);
            }
        });
    }

    /**
     * Starts a scoped count through the protected tmsh driver.
     * @param query exact selector for the count
     * @return a cancellable future containing the count from the verified device
     */
    public BigipFuture<PersistenceCount> persistenceCount(PersistenceQuery query) {
        var scope = NativeText.encode(PersistenceCount.wire(Objects.requireNonNull(query, "query")), "persistence query");
        return reportText((pointer, call) -> Native.devicePersistenceCount(pointer, scope, call),
            json -> PersistenceCount.fromNative(json, query));
    }

    /**
     * Reads the installed Declarative Onboarding (DO) extension and its schema range.
     *
     * @return the extension, or a failed future if the device has no DO extension
     */
    public BigipFuture<OnboardingExtension> onboardingExtension() {
        return report(Native::deviceOnboardingExtension, fields -> new OnboardingExtension(
            (String) fields.get("version"), (String) fields.get("schema_current"),
            (String) fields.get("schema_minimum")));
    }

    /**
     * Reads the device and reports the scope of a DO deployment, including possible changes to
     * objects and fields omitted from the declaration. Does not submit a task.
     *
     * @param document the desired DO declaration as JSON
     * @return the scope, with names and no declaration values
     */
    public BigipFuture<OnboardingPreview> onboardingPreview(String document) {
        var encoded = NativeText.encode(document, "DO declaration");
        return reportText((device, call) -> Native.deviceOnboardingPreview(device, encoded, call),
            OnboardingPreview::read);
    }

    /**
     * Compares the native fields set by a DO declaration with fresh observations.
     * Also read {@link #onboardingPreview} to check possible effects on omitted objects.
     *
     * @param document the desired DO declaration as JSON
     * @return the comparison, without secret values
     */
    public BigipFuture<OnboardingChanges> onboardingChanges(String document) {
        var encoded = NativeText.encode(document, "DO declaration");
        return reportText((device, call) -> Native.deviceOnboardingChanges(device, encoded, call),
            OnboardingChanges::read);
    }

    /**
     * Reads one DO task on this device. The result is a point-in-time observation.
     *
     * @param id the UUID of the task on this device
     * @return the task observation
     */
    public BigipFuture<OnboardingTask> onboardingTask(String id) {
        var encoded = NativeText.encode(id, "DO task ID");
        return report((device, call) -> Native.deviceOnboardingTask(device, encoded, call), fields -> {
            var code = (Number) fields.get("result_code");
            var state = OnboardingTask.State.valueOf(((String) fields.get("state")).toUpperCase(Locale.ROOT));
            return new OnboardingTask((String) fields.get("id"), state,
                code == null ? OptionalInt.empty() : OptionalInt.of(code.intValue()),
                (Boolean) fields.get("rolled_back"), Optional.ofNullable((String) fields.get("message_id")));
        });
    }

    /** {@return a new transaction with a new request ID. No I/O} */
    public AsyncTransaction transaction() { return new AsyncTransaction(this, open(null)); }

    /**
     * Returns a new transaction. No I/O.
     *
     * @param requestId request ID. A second submit with the same ID finds the same run
     * @return the transaction
     */
    public AsyncTransaction transaction(String requestId) {
        return new AsyncTransaction(this, open(NativeText.encode(requestId, "request ID")));
    }

    /**
     * Drafts a Declarative API workload from JSON. No I/O.
     *
     * @param document the desired declaration
     * @param owner the workload owner
     * @param requestId the durable request ID, or null to allocate one
     * @return the workload transaction
     */
    public AsyncTransaction declaredWorkload(String document, String owner, String requestId) {
        return new AsyncTransaction(this, declaredNative(document, owner, requestId));
    }

    /**
     * Plans the deployment of one tenant of an AS3 declaration. AS3 owns the full partition of the
     * tenant, and deletes each object that is there and not in the declaration. Call
     * {@link AsyncTransaction#compare} before the preview or the commit. No I/O.
     *
     * @param declaration the declaration in JSON, with a token in place of each secret, such as
     *     {@code {"secret": "probe", "version": "1"}}
     * @param tenant the tenant
     * @param owner the workload owner
     * @param requestId the durable request ID, or null to allocate one
     * @return the transaction
     */
    public AsyncTransaction as3Workload(String declaration, String tenant, String owner, String requestId) {
        return new AsyncTransaction(this, as3Native(declaration, tenant, owner, requestId));
    }

    /**
     * Plans the removal of an AS3 tenant with each object in its partition. No I/O.
     *
     * @param tenant the tenant
     * @param owner the workload owner
     * @param requestId the durable request ID, or null to allocate one
     * @return the transaction
     */
    public AsyncTransaction as3Retirement(String tenant, String owner, String requestId) {
        return new AsyncTransaction(this, as3RetirementNative(tenant, owner, requestId));
    }

    /**
     * Renders a template of FAST on the device. FAST makes no application, and gets a marker in place
     * of each secret.
     *
     * @param request the request in JSON, with {@code name} and {@code parameters}
     * @return the application
     */
    public BigipFuture<FastApplication> fastRender(String request) {
        var text = NativeText.encode(request, "request");
        return NativeCall.start(executor, call ->
            new FastApplication(handle.use(pointer -> Native.deviceFastRender(pointer, text, call))));
    }

    /**
     * Plans the deployment of an application that FAST rendered. AS3 deploys it with the other
     * applications of the tenant, as the device has them. No I/O.
     *
     * @param application the application, from {@link #fastRender}
     * @param owner the workload owner
     * @param requestId the durable request ID, or null to allocate one
     * @return the transaction
     */
    public AsyncTransaction fastWorkload(FastApplication application, String owner, String requestId) {
        return new AsyncTransaction(this, fastNative(application, owner, requestId));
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
    public AsyncTransaction fastRetirement(String tenant, String application, String owner, String requestId) {
        return new AsyncTransaction(this, fastRetirementNative(tenant, application, owner, requestId));
    }

    /**
     * Drafts a DO deployment. No I/O. Review the scope with {@link #onboardingPreview} first.
     * DO can remove or restore settings that the declaration omits. A submit uses the checked
     * transaction and journal. If the wait stops after admission, continue the same run.
     *
     * @param reviewed the reviewed DO declaration as JSON
     * @param document a token for the exact version of the declaration to send
     * @param requestId the durable request ID, or null to allocate one
     * @return the deployment transaction
     */
    public AsyncTransaction onboardingDeployment(String reviewed, SecretToken document, String requestId) {
        return new AsyncTransaction(this, onboardingNative(reviewed, document, requestId));
    }

    /**
     * Returns a transaction from the stored form of a preview. Qualify reads again.
     *
     * @param stored stored form, from {@link Draft#stored}
     * @return the transaction
     */
    public AsyncTransaction restore(String stored) { return new AsyncTransaction(this, restoreNative(stored)); }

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
     * @throws IllegalArgumentException if the expected view is not from a load
     */
    public BigipFuture<List<Claim>> adopt(List<Key> keys, Adoption adoption) {
        Objects.requireNonNull(adoption, "adoption");
        var texts = ToNative.keys(keys);
        var owner = NativeText.encode(adoption.owner(), "owner");
        var managed = ToNative.texts(adoption.managed(), "field");
        var actor = NativeText.encode(adoption.actor(), "actor");
        var approval = NativeText.encode(adoption.approval(), "approval");
        var expected = adoption.expected().map(view -> {
            if (view.handle == null) throw new IllegalArgumentException("The expected view is not from a load");
            return view.handle;
        });
        return NativeCall.start(executor, call -> FromNative.claims(handle.use(pointer -> expected
            .map(view -> view.use(v -> Native.deviceAdopt(pointer, texts, owner, managed, actor,
                approval, v, call)))
            .orElseGet(() -> Native.deviceAdopt(pointer, texts, owner, managed, actor, approval, 0,
                call)))));
    }

    /**
     * Returns the ownership claim of each key. Reads the journal only.
     *
     * @param keys keys of the objects
     * @return the claim of each key, or empty if its object has none
     */
    public List<Optional<Claim>> claims(List<Key> keys) {
        var texts = ToNative.keys(keys);
        return FromNative.someClaims(handle.use(pointer -> Native.deviceClaims(pointer, texts)));
    }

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
        var texts = ToNative.keys(keys);
        var ownerText = NativeText.encode(owner, "owner");
        var actorText = NativeText.encode(actor, "actor");
        var approvalText = NativeText.encode(approval, "approval");
        return FromNative.claims(handle.use(pointer -> Native.deviceRelinquish(pointer, texts, ownerText,
            actorText, approvalText)));
    }

    long open(byte[] requestId) { return handle.use(pointer -> Native.deviceTransaction(pointer, requestId)); }

    long declaredNative(String document, String owner, String requestId) {
        var text = NativeText.encode(document, "declaration");
        var name = NativeText.encode(owner, "owner");
        var id = requestId == null ? null : NativeText.encode(requestId, "request ID");
        return handle.use(pointer -> Native.deviceDeclaredWorkload(pointer, text, name, id));
    }

    long as3Native(String declaration, String tenant, String owner, String requestId) {
        var text = NativeText.encode(declaration, "declaration");
        var name = NativeText.encode(tenant, "tenant");
        var ownerText = NativeText.encode(owner, "owner");
        var id = requestIdOf(requestId);
        return handle.use(pointer -> Native.deviceAs3Workload(pointer, text, name, ownerText, id));
    }

    long as3RetirementNative(String tenant, String owner, String requestId) {
        var name = NativeText.encode(tenant, "tenant");
        var ownerText = NativeText.encode(owner, "owner");
        var id = requestIdOf(requestId);
        return handle.use(pointer -> Native.deviceAs3Retirement(pointer, name, ownerText, id));
    }

    long fastNative(FastApplication application, String owner, String requestId) {
        Objects.requireNonNull(application, "application");
        var ownerText = NativeText.encode(owner, "owner");
        var id = requestIdOf(requestId);
        try {
            return handle.use(pointer -> application.handle.use(rendered ->
                Native.deviceFastWorkload(pointer, rendered, ownerText, id)));
        } finally {
            Reference.reachabilityFence(application);
        }
    }

    long fastRetirementNative(String tenant, String application, String owner, String requestId) {
        var tenantText = NativeText.encode(tenant, "tenant");
        var name = NativeText.encode(application, "application");
        var ownerText = NativeText.encode(owner, "owner");
        var id = requestIdOf(requestId);
        return handle.use(pointer -> Native.deviceFastRetirement(pointer, tenantText, name, ownerText, id));
    }

    private static byte[] requestIdOf(String requestId) {
        return requestId == null ? null : NativeText.encode(requestId, "request ID");
    }

    long onboardingNative(String reviewed, SecretToken document, String requestId) {
        Objects.requireNonNull(document, "document");
        var text = NativeText.encode(reviewed, "reviewed DO declaration");
        var secret = NativeText.encode(document.secret(), "secret");
        var source = document.source().map(name -> NativeText.encode(name, "source")).orElse(null);
        var version = document.version().map(name -> NativeText.encode(name, "version")).orElse(null);
        var request = requestId == null ? null : NativeText.encode(requestId, "request ID");
        return handle.use(pointer -> Native.deviceOnboarding(pointer, text, secret, source, version, request));
    }

    long restoreNative(String stored) {
        var text = NativeText.encode(stored, "stored preview");
        return handle.use(pointer -> Native.deviceRestore(pointer, text));
    }
}
