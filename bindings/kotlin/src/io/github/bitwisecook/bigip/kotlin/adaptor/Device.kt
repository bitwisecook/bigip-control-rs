// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.AccountAccess
import io.github.bitwisecook.bigip.adaptor.Adoption
import io.github.bitwisecook.bigip.adaptor.AsyncDevice
import io.github.bitwisecook.bigip.adaptor.CacheStatus
import io.github.bitwisecook.bigip.adaptor.Claim
import io.github.bitwisecook.bigip.adaptor.DeviceIdentity
import io.github.bitwisecook.bigip.adaptor.EncryptedUcsReceipt
import io.github.bitwisecook.bigip.adaptor.EncryptedUcsRequest
import io.github.bitwisecook.bigip.adaptor.FastApplication
import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.adaptor.LoadOptions
import io.github.bitwisecook.bigip.adaptor.OnboardingChanges
import io.github.bitwisecook.bigip.adaptor.OnboardingExtension
import io.github.bitwisecook.bigip.adaptor.OnboardingPreview
import io.github.bitwisecook.bigip.adaptor.OnboardingTask
import io.github.bitwisecook.bigip.adaptor.PresentCopy
import io.github.bitwisecook.bigip.adaptor.RrdArchive
import io.github.bitwisecook.bigip.adaptor.View
import io.github.bitwisecook.bigip.model.Kinds
import io.github.bitwisecook.bigip.model.Ref
import io.github.bitwisecook.bigip.model.Target
import io.github.bitwisecook.bigip.model.TypedObject
import io.github.bitwisecook.bigip.secret.SecretToken
import java.io.OutputStream
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.future.await
import kotlinx.coroutines.withContext
import java.util.Optional
import kotlin.reflect.KClass
import kotlin.time.Duration
import kotlin.time.Instant
import kotlin.time.toJavaDuration
import kotlin.time.toKotlinInstant

/**
 * Access to one authority through its configured driver or driver list. More than one coroutine
 * can use the device.
 *
 * [Adaptor.device] selects the authority without reading it. [load] suspends while it reads
 * through the driver. The returned view keeps the observations from that load. Looking up
 * an object or following a link in the view is synchronous and does no I/O.
 *
 * <a id="kotlin-device-observation-flow"></a>
 *
 * <a href="../../../../bindings/kotlin/docs/getting-started.html#listener-observation-diagram"><img src="../../../../docs/guides/observation-flow.svg" alt="The device reads through a driver and returns a view with observations."/></a>
 *
 * <a id="kotlin-device-load-archive"></a>
 *
 * ## Load the listener configuration from an archive
 *
 * In the full example, `driver` reads the supplied UCS and `name` is `/Shop/checkout`.
 * The example uses `runBlocking` at the command-line boundary. In a coroutine, call [load]
 * directly. The `use` block closes the adaptor when it returns. The returned view remains
 * usable after that block.
 *
 * ```kotlin
 * val view = Adaptor.open(mapOf("backup" to driver)).use { adaptor ->
 *     runBlocking {
 *         adaptor.device("backup").load(
 *             Virtual::class,
 *             follow = listOf("profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"),
 *         )
 *     }
 * }
 * val server = view.get<Virtual>(name)
 * ```
 *
 * The full example follows the loaded links to the saved certificate and key. The supplied
 * archive gives `the pair matches`.
 *
 * <a href="../../../../bindings/kotlin/docs/getting-started.html#listener-observation-diagram">Run the full archive example</a> ·
 * <a href="../../../../python-api/glossary.html#term-Observation">Observation glossary entry</a>
 */
class Device internal constructor(private val device: AsyncDevice) {
    /** The authority. */
    val authority: String get() = device.authority()

    /** Returns the key of an object. No I/O. */
    fun key(kind: String, path: String): Key = device.key(kind, path)

    /** Loads fresh objects into a view. */
    suspend fun load(options: LoadOptions): View = device.load(options).await()

    /**
     * Suspends until a read returns. A [Driver][io.github.bitwisecook.bigip.kotlin.driver.Driver]
     * cache can return an earlier observation if it is younger than both limits.
     * Use [load] for fresh evidence. Checked transaction reads stay fresh.
     *
     * @param options the objects and links to read
     * @param maxAge oldest allowed answer, rounded down to milliseconds
     */
    suspend fun loadKept(options: LoadOptions, maxAge: Duration): View {
        return device.loadKept(options, limit(maxAge)).await()
    }

    /** Reads the name of each object of a class, such as `names(Pool::class)`, without its settings. The device answers. */
    suspend fun <T : TypedObject> names(type: KClass<T>): List<Ref<T>> = device.names(type.java).await()

    /** Reads the key of each object of a kind, such as `ltm/pool`, without its settings. The device answers. */
    suspend fun names(kind: String): List<Key> = device.names(kind).await()

    /** As [names], and permits kept answers by the rule of [loadKept]. */
    suspend fun <T : TypedObject> namesKept(type: KClass<T>, maxAge: Duration): List<Ref<T>> =
        device.namesKept(type.java, limit(maxAge)).await()

    /** As [names], and permits kept answers by the rule of [loadKept]. */
    suspend fun namesKept(kind: String, maxAge: Duration): List<Key> = device.namesKept(kind, limit(maxAge)).await()

    /**
     * Reads the copy that traffic uses in the place of a WAF policy or an access profile, after a change
     * through a copy. Null means that traffic uses the object itself, or neither.
     */
    suspend fun presentCopy(original: Key): PresentCopy? = device.presentCopy(original).await().orElse(null)

    /** Returns the status of each cache in the driver, an inner cache before the outer one. No I/O. */
    fun caches(): List<CacheStatus> = device.caches()

    /** Empties each cache of the device, for example after a change in the Configuration utility. */
    fun clearCaches() = device.clearCaches()

    /**
     * Loads every object of some classes, such as `load(Virtual::class, follow = listOf("pool"))`.
     * [follow] has paths of links with the catalogue names of the fields: the view then also has the
     * objects at their ends. Set [whole] if the account sees every partition: a missing object is
     * then absent. With [partial], a kind that the device refuses does not fail the load, and
     * `view.refused()` has it.
     */
    suspend fun load(
        vararg types: KClass<out TypedObject>,
        follow: List<String> = emptyList(),
        whole: Boolean = false,
        partial: Boolean = false,
    ): View = load(LoadOptions(types.map { Kinds.of(it.java) }, emptyList(), follow, whole, partial))

    /** Loads objects by name, such as `load(ref<Pool>("/Common/web"))`. */
    suspend fun load(
        vararg targets: Target,
        follow: List<String> = emptyList(),
        whole: Boolean = false,
    ): View = load(LoadOptions(emptyList(), targets.map { it.ref() }, follow, whole, false))

    /** Loads every object of some kinds by their catalogue names, such as `ltm/pool`. */
    suspend fun load(vararg kinds: String): View = load(LoadOptions.kinds(*kinds))

    /** Loads objects by key. */
    suspend fun load(vararg keys: Key): View = load(LoadOptions.keys(keys.toList()))

    /** Returns the version of the device, from one read. An archive throws `UnsupportedException`. */
    suspend fun identity(): DeviceIdentity = device.identity().await()

    /**
     * Streams an existing encrypted UCS to private [staging] and returns its verified receipt.
     * A cancelled coroutine requests cancellation and waits for an active write or flush to finish.
     * Close staging successfully before publishing, and discard it after failure.
     */
    suspend fun downloadEncryptedUcs(
        request: EncryptedUcsRequest,
        maxBytes: Long,
        staging: OutputStream,
        timeout: Duration = Duration.ZERO,
    ): EncryptedUcsReceipt {
        require(timeout.isFinite() && !timeout.isNegative()) { "UCS timeout must be finite and non-negative" }
        val transfer = device.downloadEncryptedUcs(request, maxBytes, staging, timeout.toJavaDuration())
        return try {
            transfer.completion().await()
        } catch (cancelled: CancellationException) {
            transfer.requestCancellation()
            withContext(NonCancellable) {
                runCatching { transfer.completion().await() }
            }
            throw cancelled
        }
    }

    /** Returns what the account of the driver can do, or null if the source has no account. */
    suspend fun access(): AccountAccess? = device.access().await().orElse(null)

    /**
     * Copies a verified original RRD image using [provider] on a native worker.
     * Cancellation stops further copy admission. Provider I/O needs finite deadlines.
     */
    suspend fun rrdArchive(
        expected: RrdArchive.Origin,
        request: RrdArchive.Request,
        provider: RrdArchive.Provider,
    ): RrdArchive = device.rrdArchive(expected, request, provider).await()

    /** Returns a JSON statistics facet joined to [view], a view loaded from this device. */
    suspend fun statistics(view: View, kind: String): String = device.statistics(view, kind).await()

    /** Counts scoped records through the protected tmsh driver. Cancellation ends the read. */
    suspend fun persistenceCount(query: PersistenceQuery): PersistenceCount =
        PersistenceCount(device.persistenceCount(query.toJava()).await())

    /**
     * Returns a new transaction. No I/O. A second submit with the same request ID finds the same run.
     * With [owner], it changes objects for that owner: a claim of another owner is a blocker. Without
     * one, it changes only unclaimed objects.
     */
    fun transaction(requestId: String? = null, owner: String? = null): Transaction {
        val tx = if (requestId == null) device.transaction() else device.transaction(requestId)
        try {
            if (owner != null) tx.setOwner(owner)
        } catch (failure: Throwable) {
            tx.close()
            throw failure
        }
        return Transaction(tx)
    }

    /**
     * Runs a block on a new transaction, and then frees it. An exception discards the draft. A run that
     * the block submitted continues.
     */
    suspend fun <T> transaction(
        requestId: String? = null,
        owner: String? = null,
        block: suspend Transaction.() -> T,
    ): T = transaction(requestId, owner).use { it.block() }

    /**
     * Records ownership claims of existing objects, with no change to their fields: the live revision,
     * the [managed] fields (none is the full object), the [actor] and the [approval]. With [expected],
     * each object must be as that view read it. All claims are written, or none.
     */
    suspend fun adopt(
        keys: List<Key>,
        owner: String,
        actor: String,
        approval: String,
        managed: List<String> = emptyList(),
        expected: View? = null,
    ): List<Claim> =
        device.adopt(keys, Adoption(owner, managed, actor, approval, Optional.ofNullable(expected))).await()

    /** The ownership claim of each key, or null. Reads the journal only. */
    fun claims(keys: List<Key>): List<Claim?> = device.claims(keys).map { it.orElse(null) }

    /** Ends the management of objects by their owner, and leaves the objects in place. Journal only. */
    fun relinquish(keys: List<Key>, owner: String, actor: String, approval: String): List<Claim> =
        device.relinquish(keys, owner, actor, approval)

    /** Reads the installed Declarative Onboarding (DO) extension and schema range. */
    suspend fun onboardingExtension(): OnboardingExtension = device.onboardingExtension().await()

    /** Reads the scope of a DO deployment, including possible effects on settings the declaration omits. */
    suspend fun onboardingPreview(document: String): OnboardingPreview = device.onboardingPreview(document).await()

    /** Compares native fields set by a DO declaration with fresh observations. The result has no secrets. */
    suspend fun onboardingChanges(document: String): OnboardingChanges = device.onboardingChanges(document).await()

    /** Reads one DO task on this device. The result is a point-in-time observation. */
    suspend fun onboardingTask(id: String): OnboardingTask = device.onboardingTask(id).await()

    /**
     * Drafts a DO deployment. No I/O. Review [onboardingPreview] first: DO can remove or restore
     * settings the declaration omits. The [document] token must pin the exact version to send.
     * Submit through [Transaction.submit]. After admission, continue the same [Run] if a wait stops.
     */
    fun onboardingDeployment(reviewed: String, document: SecretToken, requestId: String? = null): Transaction =
        Transaction(device.onboardingDeployment(reviewed, document, requestId))

    /** Drafts a Declarative API workload from JSON. No I/O. */
    fun declaredWorkload(document: String, owner: String, requestId: String? = null): Transaction =
        Transaction(device.declaredWorkload(document, owner, requestId))

    /**
     * Plans the deployment of one [tenant] of an AS3 [declaration] in JSON. AS3 owns the full partition of
     * the tenant, and deletes each object that is there and not in the declaration. The declaration has a
     * token in place of each secret, such as `{"secret": "probe", "version": "1"}`. Call
     * [Transaction.compare] before the preview or the commit. No I/O.
     */
    fun as3Workload(declaration: String, tenant: String, owner: String, requestId: String? = null): Transaction =
        Transaction(device.as3Workload(declaration, tenant, owner, requestId))

    /** Plans the removal of an AS3 tenant with each object in its partition. No I/O. */
    fun as3Retirement(tenant: String, owner: String, requestId: String? = null): Transaction =
        Transaction(device.as3Retirement(tenant, owner, requestId))

    /**
     * Renders a template of FAST on the device. The [request] is JSON with `name` and `parameters`. FAST
     * makes no application, and gets a marker in place of each secret.
     */
    suspend fun fastRender(request: String): FastApplication = device.fastRender(request).await()

    /**
     * Plans the deployment of an application that FAST rendered. AS3 deploys it with the other
     * applications of the tenant, as the device has them. No I/O.
     */
    fun fastWorkload(application: FastApplication, owner: String, requestId: String? = null): Transaction =
        Transaction(device.fastWorkload(application, owner, requestId))

    /**
     * Plans the removal of one [application] of FAST. The others of the tenant stay. The last one goes
     * with [as3Retirement]. No I/O.
     */
    fun fastRetirement(tenant: String, application: String, owner: String, requestId: String? = null): Transaction =
        Transaction(device.fastRetirement(tenant, application, owner, requestId))

    /** Returns a transaction from the stored form of a preview. Qualify reads again. */
    fun restore(stored: String): Transaction = Transaction(device.restore(stored))
}

private fun limit(maxAge: Duration): java.time.Duration {
    require(maxAge.isFinite() && !maxAge.isNegative()) { "Maximum age must be finite and non-negative" }
    return maxAge.toJavaDuration()
}

/**
 * The time of the oldest answer in the view, or null for an archive or a view that the program made.
 * Without a kept answer, it is the time of the load.
 */
val View.readAt: Instant? get() = readAt().map { it.toKotlinInstant() }.orElse(null)
