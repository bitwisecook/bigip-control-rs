// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The adaptor in Kotlin: suspend calls over the fixture device, a suspend driver and resolver,
// and a cancellation of a coroutine, which ends the request before the admission and stops only the
// wait after it, and a prepared transaction. Run it with -ea and -Xcheck:jni.

import io.github.bitwisecook.bigip.Json
import io.github.bitwisecook.bigip.adaptor.Desired
import io.github.bitwisecook.bigip.adaptor.LoadOptions
import io.github.bitwisecook.bigip.adaptor.Presence
import io.github.bitwisecook.bigip.adaptor.Value
import io.github.bitwisecook.bigip.driver.ArchiveFormat
import io.github.bitwisecook.bigip.driver.RestMethod
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.errors.ConflictException
import io.github.bitwisecook.bigip.errors.NotFoundException
import io.github.bitwisecook.bigip.errors.StaleException
import io.github.bitwisecook.bigip.errors.InvalidException
import io.github.bitwisecook.bigip.errors.IntegrityException
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.LogKind
import io.github.bitwisecook.bigip.kotlin.adaptor.LogOrigin
import io.github.bitwisecook.bigip.kotlin.adaptor.LogReader
import io.github.bitwisecook.bigip.kotlin.adaptor.LogSource
import io.github.bitwisecook.bigip.kotlin.adaptor.PersistenceQuery
import io.github.bitwisecook.bigip.kotlin.adaptor.InventoryQuery
import io.github.bitwisecook.bigip.kotlin.adaptor.InventoryScope
import io.github.bitwisecook.bigip.kotlin.adaptor.InventoryLink
import io.github.bitwisecook.bigip.kotlin.adaptor.InventorySearch
import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.kotlin.adaptor.Providers
import io.github.bitwisecook.bigip.kotlin.adaptor.Run
import io.github.bitwisecook.bigip.kotlin.adaptor.Transaction
import io.github.bitwisecook.bigip.kotlin.driver.ArchiveDriver
import io.github.bitwisecook.bigip.kotlin.driver.Driver
import io.github.bitwisecook.bigip.kotlin.driver.InventoryRequest
import io.github.bitwisecook.bigip.kotlin.driver.RestDriver
import io.github.bitwisecook.bigip.kotlin.driver.RrdDataset
import io.github.bitwisecook.bigip.kotlin.driver.RrdQuery
import io.github.bitwisecook.bigip.kotlin.driver.TmctlDriver
import io.github.bitwisecook.bigip.kotlin.driver.TmshDriver
import io.github.bitwisecook.bigip.kotlin.profile.ConnectionEnd
import io.github.bitwisecook.bigip.kotlin.profile.ConnectionLookup
import io.github.bitwisecook.bigip.kotlin.profile.EndpointMatch
import io.github.bitwisecook.bigip.kotlin.transport.Connection
import io.github.bitwisecook.bigip.kotlin.transport.Exchange
import io.github.bitwisecook.bigip.model.Address
import io.github.bitwisecook.bigip.secret.SecretToken
import io.github.bitwisecook.bigip.secret.SecretValue
import io.github.bitwisecook.bigip.transport.CaCertificates
import io.github.bitwisecook.bigip.transport.FixtureDevice
import io.github.bitwisecook.bigip.transport.RestRequest
import io.github.bitwisecook.bigip.transport.RestResponse
import java.net.Inet6Address
import java.nio.file.Files
import java.nio.file.Path
import java.time.Instant
import java.util.Optional
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.cancel
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlin.time.Duration.Companion.minutes

const val POOL = "/P/checkout"
const val WEB1 = "/P/web1:8443"
const val WEB2 = "/P/web2:8443"

fun check(condition: Boolean, message: () -> String = { "check failed" }) {
    if (!condition) throw AssertionError(message())
}

fun fixture(): FixtureDevice = FixtureDevice.pool(POOL, linkedMapOf(WEB1 to 2L, WEB2 to 1L))

fun ratio(lab: FixtureDevice, member: String): Long = lab.ratio(POOL, member).orElseThrow()

fun ratioPath(member: String) = listOf("members", member, "ratio")

inline fun <reified T : Throwable> expect(block: () -> Unit): T {
    try {
        block()
    } catch (thrown: Throwable) {
        if (thrown is T) return thrown
        throw AssertionError("Expected ${T::class.simpleName}, got $thrown", thrown)
    }
    throw AssertionError("Expected ${T::class.simpleName}")
}

/**
 * A suspend exchange: it gives each request to the fixture. After [arm], it holds the next read or
 * write until [release]. A held read comes before the admission, and a held write after it.
 */
class Forward(private val device: FixtureDevice) : Exchange {
    val calls = AtomicInteger()
    val writes = AtomicInteger()
    private val armed = AtomicBoolean()
    @Volatile private var holdWrite = false
    @Volatile var holding = CompletableDeferred<Unit>()
        private set
    @Volatile private var released = CompletableDeferred<Unit>()

    /** Holds the next write, or the next read. */
    fun arm(write: Boolean) {
        holdWrite = write
        holding = CompletableDeferred()
        released = CompletableDeferred()
        armed.set(true)
    }

    fun release() {
        released.complete(Unit)
    }

    override suspend fun send(request: io.github.bitwisecook.bigip.transport.RestRequest) =
        run {
            calls.incrementAndGet()
            val write = request.method() != "GET"
            if (write) writes.incrementAndGet()
            if (holdWrite == write && armed.compareAndSet(true, false)) {
                holding.complete(Unit)
                withTimeout(10_000) { released.await() }
            }
            device.answer(request)
        }
}

suspend fun waitForRun(tx: Transaction): Run {
    repeat(200) {
        tx.run?.let { return it }
        delay(10)
    }
    throw AssertionError("The run was not admitted")
}

suspend fun anAs3DraftIsLocalAndComparisonNeedsAnAs3Route() {
    fixture().use { lab ->
        val exchange = Forward(lab)
        Adaptor.open(mapOf("east-a" to RestDriver(Connection.exchange(exchange, verifiesTls = true)))).use { adaptor ->
            val device = adaptor.device("east-a")
            val declaration = """
                {"class":"ADC","schemaVersion":"3.50.0","Shop":{"class":"Tenant",
                 "Web":{"class":"Application","template":"generic"}}}
                """
            val before = exchange.calls.get()
            device.as3Workload(declaration, tenant = "Shop", owner = "payments", requestId = "shop-as3").use { draft ->
                check(draft.requestId == "shop-as3" && draft.run == null)
                check(!draft.preview().ready())
                val wrongTenant = expect<InvalidException> {
                    device.as3Workload(declaration, tenant = "Other", owner = "payments").close()
                }
                check(wrongTenant.code() == "bigip.preview.path")
                check(exchange.calls.get() == before)
                expect<BigipException> { draft.compare() }
                check(draft.run == null && exchange.writes.get() == 0)
            }
        }
    }
}

suspend fun aLoadAndATransactionBlock() {
    fixture().use { lab ->
        Adaptor.open(mapOf("east-a" to RestDriver(Connection.fixture(lab)))).use { adaptor ->
            val device = adaptor.device("east-a")
            check(device.authority == "east-a")
            val pool = device.key("ltm/pool", POOL)
            val view = device.load(pool)
            val observed = view.observation(pool).orElseThrow()
            check(observed.presence() == Presence.PRESENT)
            check(observed.parts().values.first().value("ratio").orElseThrow() == Value.Number(2))

            device.declaredWorkload(
                """
                {"partition":"P","name":"shop","resources":[
                  {"kind":"tm:ltm:pool","properties":{"name":"web"}}
                ]}
                """,
                owner = "payments",
                requestId = "shop",
            ).use { draft -> check(draft.requestId == "shop") }

            val outcome = device.transaction("kotlin-1") {
                set(pool, ratioPath(WEB1), 5L)
                check(preview().json().contains("\"requirements\":[\"ltm pool $POOL\"]")) { preview().json() }
                load()
                check(preview().changes().size == 1)
                commit()
            }
            check(outcome.committed && ratio(lab, WEB1) == 5L && ratio(lab, WEB2) == 1L)
            check(adaptor.run(outcome.run.id).status().state() == "committed")
            check(outcome.revert().committed && ratio(lab, WEB1) == 2L)

            val pending = expect<BigipException> {
                device.transaction {
                    converge(pool, mapOf("description" to Desired.pending("the cloud address")))
                    load()
                    qualify()
                }
            }
            check(pending.code() == "bigip.preview.pending") { pending.code() }
        }
    }
}

suspend fun aNamedEntryIsAddedOrDeleted() {
    fixture().use { lab ->
        Adaptor.open(mapOf("east-a" to RestDriver(Connection.fixture(lab)))).use { adaptor ->
            val device = adaptor.device("east-a")
            val pool = device.key("ltm/pool", POOL)
            val web3 = pool.part("ltm/pool/members", "/P/web3:8443")
            check(web3.parent().orElseThrow() == pool && pool.parent().isEmpty)
            check(web3 != device.key("ltm/pool", "/P/other").part(web3.kind(), web3.name()))

            // The key of a part from a view names the same member.
            val web1 = device.load(pool).observation(pool).orElseThrow().parts().getValue(WEB1).key()
            check(web1 == pool.part("ltm/pool/members", WEB1))
            device.transaction("members-1") {
                add(web3, mapOf("ratio" to Value.Number(5)))
                delete(web1)
                load()
                check(preview().ready() && preview().changes().map { it.key() } == listOf(web3, web1))
                check(commit().committed)
            }
            check(ratio(lab, web3.name()) == 5L && ratio(lab, WEB2) == 1L)
            check(device.load(pool).observation(pool).orElseThrow().parts().keys == setOf(WEB2, web3.name()))
        }
    }
}

suspend fun theInputsOfAnIappGiveAWarning() {
    // A device with no iApp service and no AS3, and a folder for the service.
    val exchange = Exchange { request ->
        RestResponse.of(if ("/application/service/" in request.target() || "~appsvcs" in request.target()) 404 else 200,
            mapOf("Content-Type" to listOf("application/json")), """{"fullPath":"/P"}""".toByteArray())
    }
    Adaptor.open(mapOf("east-a" to RestDriver(Connection.exchange(exchange)))).use { adaptor ->
        val device = adaptor.device("east-a")
        val service = device.key("sys/application/service", "/P/shop.app/shop")
        device.transaction().use { tx ->
            tx.set(service, listOf("review"), """{"path":"/P/web","generation":5}""")
            tx.secret(service, listOf("parameters"), SecretToken("inputs", Optional.empty(), Optional.of("v1")))
            tx.load()
            val warnings = tx.preview().warnings()
            check(warnings.size == 1 && "a double quote or a backslash" in warnings[0].message.orEmpty()) { warnings.toString() }
        }
    }
}

suspend fun aSuspendDriverCarriesASecret() {
    fixture().use { plain ->
        plain.verified().use { lab ->
            lab.addMonitor("/P/probe", 5)
            val driver = Forward(lab)
            val providers = Providers.inMemory().secrets { lookup ->
                if (lookup.location() == "probe-v1") SecretValue.of("dummy-one") else null
            }
            Adaptor.open(mapOf("east-a" to RestDriver(Connection.exchange(driver, verifiesTls = true))), providers).use { adaptor ->
                val device = adaptor.device("east-a")
                val probe = device.key("ltm/monitor/http", "/P/probe")
                val outcome = device.transaction {
                    secret(probe, listOf("password"), SecretToken.named("probe-v1"))
                    load()
                    check(!preview().json().contains("dummy"))
                    val steps = preview().irreversible()
                    check(steps.size == 1 && steps[0].code() == "bigip.preview.irreversible") { steps.toString() }
                    val refused = expect<BigipException> { commit() }
                    check(refused.code() == "bigip.qualify.irreversible") { refused.code() }
                    acceptIrreversible()
                    commit()
                }
                check(outcome.committed && lab.hasPassword("/P/probe") && driver.calls.get() > 0)
                val refused = expect<BigipException> { outcome.revert() }
                check(refused.code() == "bigip.revert.irreversible") { refused.code() }
            }
        }
    }
}

suspend fun aCancellationStopsOnlyTheWait() {
    fixture().use { lab ->
        val driver = Forward(lab)
        Adaptor.open(mapOf("east-a" to RestDriver(Connection.exchange(driver)))).use { adaptor ->
            val device = adaptor.device("east-a")
            val pool = device.key("ltm/pool", POOL)
            device.transaction("late") {
                set(pool, ratioPath(WEB1), 6L)
                driver.arm(write = true)
                expect<TimeoutCancellationException> { withTimeout(500) { commit() } }
                check(driver.holding.isCompleted) { "the limit passed after the admission" }
                driver.release()
                val outcome = waitForRun(this).outcome()
                check(outcome.committed && ratio(lab, WEB1) == 6L && lab.commits() == 1)
            }
        }
    }
}

/** Waits for the work that a cancellation stopped, and checks that it sent nothing and has no run. */
suspend fun expectNoRun(lab: FixtureDevice, driver: Forward, tx: Transaction) {
    delay(300)
    check(tx.run == null) { "a cancellation before the admission gives no run" }
    check(lab.commits() == 0 && lab.writes() == 0L && driver.writes.get() == 0) { "nothing is sent" }
}

suspend fun aCancellationBeforeTheAdmissionEndsTheRequest() {
    fixture().use { lab ->
        val driver = Forward(lab)
        Adaptor.open(mapOf("east-a" to RestDriver(Connection.exchange(driver)))).use { adaptor ->
            val device = adaptor.device("east-a")
            val pool = device.key("ltm/pool", POOL)
            device.transaction("early-timeout") {
                set(pool, ratioPath(WEB1), 7L)
                driver.arm(write = false)
                expect<TimeoutCancellationException> { withTimeout(100) { commit() } }
                check(driver.holding.isCompleted) { "the limit passed during the read" }
                driver.release()
                expectNoRun(lab, driver, this)
            }
            coroutineScope {
                device.transaction("early-job") {
                    set(pool, ratioPath(WEB1), 8L)
                    driver.arm(write = false)
                    val job = launch { commit() }
                    driver.holding.await()
                    job.cancel()
                    job.join()
                    check(job.isCancelled)
                    driver.release()
                    expectNoRun(lab, driver, this)
                }
            }
            check(ratio(lab, WEB1) == 2L)
        }
    }
}

suspend fun aPreparedTransactionSwitchesOnCommitOrStops() {
    fixture().use { lab ->
        Adaptor.open(mapOf("east-a" to RestDriver(Connection.fixture(lab)))).use { adaptor ->
            lab.addPortal("/P/portal")
            val device = adaptor.device("east-a")
            val pool = device.key("ltm/pool", POOL)
            val item = device.key("apm/policy/policy-item", "/P/portal_ent")

            device.transaction {
                set(item, listOf("caption"), "Begin")
                set(pool, ratioPath(WEB1), 7L)
                setHoldLimit(120)
                prepare().use { prepared ->
                    check(prepared.preview.ready())
                    val state = prepared.run.status().state()
                    check(state == "prepared") { state }
                    check(ratio(lab, WEB1) == 2L && lab.locks() == 6L) { "locks ${lab.locks()}" }
                    check(prepared.commit().committed)
                    check(ratio(lab, WEB1) == 7L && lab.locks() == 0L) { "locks ${lab.locks()}" }
                    // A commit uses the handle up.
                    val done = expect<BigipException> { prepared.stop() }
                    check(done.code() == "bigip.prepare.done") { done.code() }
                }
            }

            // A stop gives up the locks and leaves traffic alone.
            device.transaction {
                set(item, listOf("caption"), "Again")
                set(pool, ratioPath(WEB1), 3L)
                prepare().use { prepared ->
                    val state = prepared.stop().state()
                    check(state == "stopped") { state }
                }
            }
            check(ratio(lab, WEB1) == 7L && lab.locks() == 0L) { "locks ${lab.locks()}" }
        }
    }
}

suspend fun anOwnerThatTrafficUsesChangesByCopyOrInPlace() {
    fixture().use { lab ->
        Adaptor.open(mapOf("east-a" to RestDriver(Connection.fixture(lab)))).use { adaptor ->
            lab.addPortal("/P/portal")
            lab.serve("/P/vs", "/P/portal")
            val device = adaptor.device("east-a")
            val item = device.key("apm/policy/policy-item", "/P/portal_ent")
            val profile = device.key("apm/profile/access", "/P/portal")

            device.transaction {
                set(item, listOf("caption"), "Begin")
                expect<InvalidException> { activation(profile, "maybe") }
                activation(profile, "in-place")
                load()
                val preview = preview()
                check(preview.ready()) { preview.blockerCodes().toString() }
                val owners = preview.inPlace()
                check(owners.size == 1 && owners[0].code() == "bigip.activation.in-place") { owners.toString() }
                check(owners[0].message!!.contains("before the switch")) { owners[0].message!! }
                check(commit().committed)
            }
            // In place: the virtual server keeps the profile, with no copy.
            check(lab.virtualProfiles("/P/vs") == 2L) { "profiles ${lab.virtualProfiles("/P/vs")}" }

            check(device.presentCopy(profile) == null)

            // An edit of an original can follow its copy.
            device.transaction {
                activation(profile, "copy")
                set(item, listOf("caption"), "First")
                load()
                check(commit().committed)
            }
            val copy = checkNotNull(device.presentCopy(profile))
            check(copy.key().name().startsWith("/P/portal_g") && copy.version().isNotEmpty()) { copy.toString() }
            device.transaction {
                followCopies()
                set(item, listOf("caption"), "Second")
                load()
                check(preview().ready()) { preview().blockerCodes().toString() }
            }

            // A kind without a choice of activation is a blocker.
            device.transaction {
                activation(device.key("ltm/pool", POOL), "copy")
                load()
                check(preview().blockerCodes() == listOf("bigip.activation.kind")) { preview().blockerCodes().toString() }
            }
        }
    }
}

suspend fun aListOfDriversReadsAndWritesThroughItsFirstDriver() {
    fixture().use { lab ->
        val driver = Forward(lab)
        Adaptor.open(mapOf("east-a" to listOf(TmshDriver(Connection.fixture(lab)), RestDriver(Connection.exchange(driver))))).use { adaptor ->
            val device = adaptor.device("east-a")
            val pool = device.key("ltm/pool", POOL)

            // The first driver answers, and gives each field that it reads.
            val view = device.load(pool)
            val observed = view.observation(pool).orElseThrow()
            check(observed.source() == "tmsh") { observed.source() }
            val name = observed.fields().keys.first()
            check(observed.sourceOf(name) == "tmsh")
            check(observed.sources().isEmpty()) { observed.sources().toString() }
            for (difference in view.differences()) {
                check(difference.source() == "tmsh" && difference.others().isNotEmpty())
            }

            // tmsh carries the whole change, so it is one switch and has no groups.
            val outcome = device.transaction("ordered-1") {
                set(pool, ratioPath(WEB1), 5L)
                load()
                check(preview().groups().isEmpty()) { preview().groups().toString() }
                acceptOrdered()
                commit()
            }
            check(outcome.committed && ratio(lab, WEB1) == 5L)
            // REST only read the version and the base MAC, to prove that both reach one device.
            check(driver.writes.get() == 0 && driver.calls.get() == 2) { "REST sent ${driver.calls.get()}" }
            outcome.acceptOrdered()
        }
        check(expect<BigipException> {
            Adaptor.open(mapOf("east-a" to listOf(RestDriver(Connection.fixture(lab)), ArchiveDriver(Connection.bytes("a.scf", ByteArray(0))))))
        }.code() == "bigip.adaptor.drivers")
        for (ca in listOf(CaCertificates.ofPem("no certificate"), CaCertificates.ofFile(Path.of("missing.pem")))) {
            check(expect<BigipException> { Connection.https("bigip.example", "admin", ca) }.code() == "bigip.connection.ca")
        }
        check(expect<BigipException> { Adaptor.open(mapOf("east-a" to emptyList<Driver>())) }.code() ==
            "bigip.adaptor.drivers")
    }
}

suspend fun anAdoptionClaimsAndBlocksAnotherOwner() {
    val journal = java.nio.file.Files.createTempDirectory("bigip-kotlin-adopt")
    fixture().use { lab ->
        val before = lab.writes()
        Adaptor.open(mapOf("east-a" to RestDriver(Connection.fixture(lab))), Providers.journal(journal)).use { adaptor ->
            val device = adaptor.device("east-a")
            val pool = device.key("ltm/pool", POOL)
            val review = device.load(pool)
            val (claim) = device.adopt(listOf(pool), "shop", "ops", "CHG-1", listOf("members"), review)
            check(claim.owner() == "shop" && claim.managed() == listOf("members") && claim.key() == pool)
            check(claim.actor() == "ops" && claim.approval() == "CHG-1" && claim.revision().isPresent)
            Adaptor.open(mapOf("east-a" to RestDriver(Connection.fixture(lab))), Providers.journal(journal)).use { later ->
                check(later.device("east-a").claims(listOf(pool)) == listOf(claim))
            }
            check(lab.writes() == before) { "an adoption writes nothing" }

            for (owner in listOf(null, "billing")) {
                device.transaction(owner = owner) {
                    set(pool, ratioPath(WEB1), 5L)
                    load()
                    check(preview().blockerCodes() == listOf("bigip.ownership.other")) { preview().blockerCodes().toString() }
                    val refused = expect<ConflictException> { commit() }
                    check(refused.code() == "bigip.ownership.other") { refused.code() }
                }
            }
            expect<ConflictException> { device.adopt(listOf(pool), "billing", "ops", "CHG-1") }
            check(ratio(lab, WEB1) == 2L)
            val outcome = device.transaction(owner = "shop") {
                set(pool, ratioPath(WEB1), 5L)
                commit()
            }
            check(outcome.committed && ratio(lab, WEB1) == 5L)
            val (gone) = device.relinquish(listOf(pool), "shop", "ops", "CHG-2")
            check(gone.owner() == "shop")
            check(device.claims(listOf(pool)) == listOf(null))
            val none = expect<NotFoundException> { device.relinquish(listOf(pool), "shop", "ops", "CHG-2") }
            check(none.code() == "bigip.ownership.none") { none.code() }

            val stale = expect<StaleException> { device.adopt(listOf(pool), "shop", "ops", "CHG-3", expected = review) }
            check(stale.code() == "bigip.adopt.changed") { stale.code() }
            val invalid = expect<InvalidException> { device.adopt(listOf(pool), "shop", "ops", "") }
            check(invalid.code() == "bigip.adopt.invalid") { invalid.code() }
        }
    }
}

suspend fun statisticsUseTheViewAndTheConfiguredTmctlDriver() {
    val shellCalls = AtomicInteger()
    val connection = Connection.exchange(Exchange { request ->
        val body = when (request.target()) {
            "/mgmt/tm/ltm/virtual/~P~service?expandSubcollections=true" ->
                """{"fullPath":"/P/service","generation":9}"""
            "/mgmt/tm/auth/user/stat-reader" ->
                """{"partitionAccess":[{"name":"all-partitions","role":"admin"}]}"""
            "/mgmt/tm/util/bash" -> {
                check(request.method() == "POST")
                shellCalls.incrementAndGet()
                """{"kind":"tm:util:bash:runstate","commandResult":"name,clientside.pkts_in\n/P/service,9007199254740993\n__bigip_shell_status=0\n"}"""
            }
            else -> error("Unexpected route ${request.target()}")
        }
        RestResponse.of(200, mapOf("Content-Type" to listOf("application/json")), body.toByteArray())
    }).withAccount("stat-reader")
    val rest = RestDriver(connection)
    val tmctl = TmctlDriver(Connection.shellOverRest(connection))
    Adaptor.open(mapOf("east-a" to listOf(tmctl, rest))).use { adaptor ->
        val device = adaptor.device("east-a")
        val view = device.load(device.key("ltm/virtual", "/P/service"))
        check(shellCalls.get() == 0)
        val facet = device.statistics(view, "ltm/virtual")
        check(facet.contains("\"source\":\"tmctl\""))
        check(facet.contains("\"ltm/virtual#clientside.pkts-in\":9007199254740993"))
        check(shellCalls.get() == 1)
    }
}

suspend fun anArchiveResolvesItsPassphraseOnlyForAnEncryptedRead() {
    val fixtures = Path.of(System.getenv("BIGIP_ARCHIVE_FIXTURES") ?: "../bigip-archive-rs/fixtures")
    if (!Files.isDirectory(fixtures)) {
        println("archive passphrase: skipped, the pinned archive fixture directory is absent")
        return
    }
    val asked = AtomicInteger()
    val deny = AtomicBoolean()
    val providers = Providers.inMemory().secrets { lookup ->
        check(lookup.location() == "archive-passphrase")
        asked.incrementAndGet()
        if (deny.get()) throw IllegalStateException("private resolver message")
        SecretValue.of(Files.readAllBytes(fixtures.resolve("sample.passphrase")))
    }
    val token = SecretToken.named("archive-passphrase")
    val plain = Connection.file(fixtures.resolve("sample.ucs"))
    val encrypted = Connection.file(fixtures.resolve("sample-encrypted.ucs"))
    val bytes = Connection.bytes("snapshot", Files.readAllBytes(fixtures.resolve("sample-encrypted.ucs")))
    val drivers = mapOf(
        "plain" to ArchiveDriver(plain, ArchiveFormat.UCS, token),
        "file" to ArchiveDriver(encrypted, ArchiveFormat.UCS, token),
        "bytes" to ArchiveDriver(bytes, passphrase = token),
        "later" to ArchiveDriver(encrypted, ArchiveFormat.UCS, token),
        "wrong" to ArchiveDriver(encrypted, ArchiveFormat.QKVIEW, token),
    )
    Adaptor.open(drivers, providers).use { adaptor ->
        suspend fun presence(authority: String): Presence {
            val device = adaptor.device(authority)
            val pool = device.key("ltm/pool", "/Common/web_pool")
            return device.load(pool).observation(pool).orElseThrow().presence()
        }
        check(presence("plain") == Presence.PRESENT)
        check(expect<BigipException> { presence("wrong") }.code() == "bigip.archive.format")
        check(asked.get() == 0)
        for (authority in listOf("file", "bytes", "file")) check(presence(authority) == Presence.PRESENT)
        check(asked.get() == 2)
        deny.set(true)
        val refused = expect<BigipException> { presence("later") }
        check(refused.code() == "bigip.archive.decrypt")
        check("private resolver message" !in refused.message.orEmpty())
    }
}

suspend fun aComposedDriverKeepsEarlierReadsOnlyWhenAsked() {
    fixture().use { lab ->
        val exchange = Forward(lab)
        val age = 1.minutes
        val leaves = listOf(RestDriver(Connection.exchange(exchange)), TmshDriver(Connection.fixture(lab)))
        Driver.ordered(leaves).use { ordered ->
            ordered.cached(age, 1_000_000).use { cache ->
                Adaptor.openDrivers(mapOf("east-a" to cache)).use { adaptor ->
                    // Closing the standalone handles does not close the registered driver.
                    ordered.close()
                    cache.close()
                    val device = adaptor.device("east-a")
                    val options = LoadOptions.keys(device.key("ltm/pool", POOL))
                    val before = exchange.calls.get()
                    check(device.loadKept(options, age).size() == 1)
                    val first = exchange.calls.get()
                    check(first > before)
                    check(device.loadKept(options, age).size() == 1 && exchange.calls.get() == first)
                    check(device.load(options).size() == 1 && exchange.calls.get() > first)
                    check(lab.writes() == 0L)
                }
            }
        }
    }
}

suspend fun cancellingInspectionStopsTheWait() = coroutineScope {
    val sent = CompletableDeferred<Unit>()
    val release = CompletableDeferred<Unit>()
    val calls = AtomicInteger()
    val driver = RestDriver(Connection.exchange(Exchange {
        calls.incrementAndGet()
        sent.complete(Unit)
        release.await()
        RestResponse.of(200, emptyMap(), byteArrayOf())
    }))
    val job = launch { driver.inspect(RestMethod.GET, "/mgmt/tm/ltm/pool") }
    try {
        withTimeout(5_000) {
            sent.await()
            job.cancelAndJoin()
            check(job.isCancelled && calls.get() == 1)
        }
    } finally {
        release.complete(Unit)
    }
}

suspend fun aRestDriverProjectsRunningInventory() {
    val page = "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0"
    val target = "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition" + page
    val poolTarget = "/mgmt/tm/ltm/pool?%24select=fullPath%2Cgeneration%2Cname%2Cpartition" + page
    val virtualTarget = "/mgmt/tm/ltm/virtual?%24select=fullPath%2Cgeneration%2Cname%2Cpartition%2Cpool" + page
    val calls = AtomicInteger()
    val generation = AtomicInteger(12)
    val collectionReads = AtomicInteger()
    val driver = RestDriver(Connection.exchange(Exchange { request ->
        calls.incrementAndGet()
        check(request.method() == "GET")
        val body = when (request.target()) {
            "/mgmt/tm/sys/version" -> """
                {"entries":{"version":{"nestedStats":{"entries":{
                    "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}
            """.trimIndent()
            "/mgmt/tm/cm/device" -> """{"items":[{"selfDevice":true,"machineId":"lab"}]}"""
            target -> {
                collectionReads.incrementAndGet()
                """
                {"kind":"tm:ltm:monitor:http:httpcollectionstate","totalItems":2,"items":[
                    {"name":"probe","partition":"Common","fullPath":"/Common/probe","generation":${generation.get()},"interval":5},
                    {"name":"probe-b","partition":"Common","fullPath":"/Common/probe-b","generation":13,"interval":6}]}
                """.trimIndent()
            }
            poolTarget -> """
                {"kind":"tm:ltm:pool:poolcollectionstate","totalItems":1,"items":[
                    {"name":"back","partition":"Common","fullPath":"/Common/back","generation":42}]}
            """.trimIndent()
            virtualTarget -> """
                {"kind":"tm:ltm:virtual:virtualcollectionstate","totalItems":2,"items":[
                    {"name":"front","partition":"Common","fullPath":"/Common/front","generation":1,"pool":"/Common/back"},
                    {"name":"pending","partition":"Common","fullPath":"/Common/pending","generation":2,"pool":"/Common/unobserved"}]}
            """.trimIndent()
            else -> error("Unexpected route ${request.target()}")
        }
        RestResponse.of(200, mapOf("Content-Type" to listOf("application/json")), body.toByteArray())
    }))
    val pool = InventoryRequest("site", "ltm/pool", "Common", emptyList(), 2, 2)
    val virtual = InventoryRequest("site", "ltm/virtual", "Common", listOf("default-pool"), 2, 2)
    driver.inventorySnapshot(listOf(pool, virtual)).use { snapshot ->
        val before = calls.get()
        val resolved = snapshot.link(Key("ltm/virtual", "/Common/front"), "default-pool")
        check(resolved.state == InventoryLink.State.RESOLVED)
        check(resolved.target?.key() == Key("ltm/pool", "/Common/back"))
        val pending = snapshot.link(Key("ltm/virtual", "/Common/pending"), "default-pool")
        check(pending.state == InventoryLink.State.NOT_LOADED && pending.target == null)
        check(calls.get() == before)
    }
    val request = InventoryRequest("site", "ltm/monitor/http", "Common", listOf("interval"), 2, 2)
    val inventory = driver.inventory(request)
    check(inventory.authority() == "site" && inventory.member() == "machineId:lab")
    check(inventory.version() == "21.1.0.1" && inventory.build() == "0.0.26" && inventory.readAt().toEpochMilli() > 0)
    check(inventory.observations().size == 2)
    val row = inventory.observations().first()
    check(row.key().name() == "/Common/probe" && row.revision().orElseThrow() == 12L)
    check(row.fields().size == 1 &&
        row.value("interval").orElseThrow() == Value.Number(5))

    val (scan, sibling) = driver.inventorySnapshot(listOf(request)).use { snapshot ->
        check(snapshot.member == "machineId:lab")
        check(snapshot.observation(Key("ltm/monitor/http", "/Common/probe"))?.revision()?.orElseThrow() == 12L)
        val beforeSearch = calls.get()
        snapshot.search(InventorySearch(listOf(
            InventorySearch.Criterion.Name("prbe", 1u),
            InventorySearch.Criterion.Equals("interval", Value.Number(5)),
        ), kind = "ltm/monitor/http")).use { matched ->
            matched.page(2).use { page ->
                check(page.rows.single().key().name() == "/Common/probe" && page.next == null)
            }
        }
        check(calls.get() == beforeSearch)
        snapshot.search(InventorySearch(listOf(InventorySearch.Criterion.Name("probe")),
            kind = "ltm/monitor/http", fields = emptyList())) to snapshot.scan(InventoryQuery("ltm/monitor/http"))
    }
    val before = calls.get()
    scan.use {
        sibling.use {
            check(scan.sharesRevision(sibling) && !scan.hasCoverage)
            scan.page(1).use { first ->
                val cursor = checkNotNull(first.next)
                check(first.rows.single().fields().isEmpty())
                try {
                    sibling.page(1, cursor).close()
                    error("A different scan accepted the cursor")
                } catch (error: BigipException) {
                    check(error.code() == "bigip.inventory.continuation")
                }
                coroutineScope {
                    val cancelled = launch(start = CoroutineStart.UNDISPATCHED) {
                        cancel()
                        scan.page(1, cursor).close()
                        error("Cancelled page was delivered")
                    }
                    cancelled.join()
                    check(cancelled.isCancelled)
                }
                scan.page(1, cursor).use { second ->
                    check(second.rows.single().key().name() == "/Common/probe-b" && second.next == null)
                }
            }
        }
    }
    check(calls.get() == before)

    val scope = InventoryScope(request.kind, request.partition)
    val query = InventoryQuery(scope.kind, scope.partition)
    val (oldScan, refreshedScan) = driver.inventorySet(listOf(request)).use { set ->
        val original = set.snapshot().use { snapshot ->
            check(snapshot.readAt == set.projection(scope).readAt())
            snapshot.scan(query)
        }
        val count = collectionReads.get()
        set.refresh(emptyList())
        check(collectionReads.get() == count)
        generation.incrementAndGet()
        set.refresh(listOf(scope, scope))
        check(collectionReads.get() == count + 1)
        original to set.snapshot().use { it.scan(query) }
    }
    oldScan.use { old ->
        refreshedScan.use { refreshed ->
            check(!old.sharesRevision(refreshed))
            old.page(2).use { check(it.rows.first().revision().orElseThrow() == 12L) }
            refreshed.page(2).use { check(it.rows.first().revision().orElseThrow() == 13L) }
        }
    }
}

/** The Kotlin values are owned, and cancellation reaches the native wait. */
private suspend fun aRestDriverReadsRrdHistory() = coroutineScope {
    val started = CompletableDeferred<Unit>()
    val release = CompletableDeferred<Unit>()
    val reads = AtomicInteger()
    val hold = AtomicBoolean()
    val driver = RestDriver(Connection.exchange(Exchange { request ->
        val body = when (request.target()) {
            "/mgmt/tm/sys/version" -> """
                {"entries":{"version":{"nestedStats":{"entries":{
                    "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}
            """.trimIndent()
            "/mgmt/tm/cm/device" -> """{"items":[{"selfDevice":true,"machineId":"lab"}]}"""
            "/mgmt/tm/util/bash" -> {
                check(request.method() == "POST")
                check(request.body().decodeToString().contains(
                    "rrdtool fetch /var/rrd/memory AVERAGE --resolution 30 --start 1700000000 --end 1700000110"))
                reads.incrementAndGet()
                if (hold.get()) {
                    started.complete(Unit)
                    release.await()
                }
                """{"kind":"tm:util:bash:runstate","commandResult":"Rtmmused Rtmmmemory\n1700000040: NaN 0\n1700000100: 25.25 90\n\n__bigip_shell_status=0\n"}"""
            }
            else -> error("Unexpected route " + request.target())
        }
        RestResponse.of(200, mapOf("Content-Type" to listOf("application/json")), body.toByteArray())
    }, verifiesTls = true))
    val query = RrdQuery(RrdDataset.MEMORY, Instant.ofEpochSecond(1_700_000_000),
        Instant.ofEpochSecond(1_700_000_110), 30)
    val sample = driver.rrdHistory(query)
    check(sample.member == "machineId:lab" && sample.version == "21.1.0.1" && sample.build == "0.0.26")
    check(sample.query == query && sample.readStartedAt.toEpochMilli() > 0)
    check(sample.columns == listOf("Rtmmmemory", "Rtmmused") && sample.observedStepSeconds == 60L)
    check(sample.rows.map { it.time } == listOf(Instant.ofEpochSecond(1_700_000_040), Instant.ofEpochSecond(1_700_000_100)))
    check(sample.rows.map { it.first to it.second } == listOf(0.0 to null, 90.0 to 25.25))
    check(reads.get() == 1)
    hold.set(true)
    val reading = launch {
        driver.rrdHistory(query)
        error("Cancelled RRD request returned a result")
    }
    try {
        withTimeout(5_000) {
            started.await()
            reading.cancelAndJoin()
        }
        check(reading.isCancelled && reads.get() == 2)
    } finally {
        release.complete(Unit)
    }
}

private fun tmshOverBashRequiresNativeSsh() {
    val ssh = Connection.ssh("bigip.invalid", "admin", Path.of("known_hosts"))
    TmshDriver(Connection.tmshOverBash(ssh))
    val refused = expect<BigipException> { Connection.tmshOverBash(Connection.https("bigip.invalid", "admin")) }
    check(refused.code() == "bigip.connection.carrier") { refused.code() }
}

private fun provisionedLogsKeepTypedEvidence() {
    val origin = LogOrigin(LogSource.LTM, "site", "machineId:lab", "21.1.0.4", "0.0.3")
    val at = Instant.ofEpochMilli(1766895270123)
    val line = "Dec 24 03:55:37 foreign-host notice mcpd[4]: 01070638:5: " +
        "Pool /Common/backend member 192.0.2.20:443 monitor status down.\n"
    val bytes = line.toByteArray()
    val split = line.indexOf("01070638")
    val batch = LogReader(origin).use { logs ->
        check(logs.push(bytes.copyOfRange(0, split), at).evidence.isEmpty())
        val gap = logs.interrupted(at).evidence.single()
        check(gap.kind == LogKind.INTERRUPTED && gap.code == null && gap.pool == null && gap.member == null)
        check(logs.push(bytes.copyOfRange(split, bytes.size), at).evidence.isEmpty())
        logs.push(bytes, at)
    }
    check(batch.origin == origin && batch.receivedAt == at)
    val report = batch.evidence.single()
    check(report.kind == LogKind.MONITOR_DOWN && report.code == "01070638")
    check(report.pool == "/Common/backend" && report.member == "192.0.2.20:443")
}

private suspend fun filteredConnectionsUseNativeRest() = coroutineScope {
    val target = "/mgmt/tm/sys/connection?options=" +
        "cs-client-addr,2001:db8::80%257,cs-client-port,4321,ss-server-port,8443,all-properties"
    val origin = AtomicInteger(8443)
    val requests = AtomicInteger()
    val hold = AtomicBoolean()
    val entered = CompletableDeferred<Unit>()
    val release = CompletableDeferred<Unit>()
    val device = Connection.exchange(object : Exchange {
        override suspend fun send(request: RestRequest): RestResponse {
            check(request.method() == "GET")
            val body = when (request.target()) {
                "/mgmt/tm/sys/version" -> """{"entries":{"version":{"nestedStats":{"entries":{
                    "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}"""
                "/mgmt/tm/cm/device" -> """{"items":[{"selfDevice":true,"machineId":"lab"}]}"""
                target -> {
                    requests.incrementAndGet()
                    if (hold.get()) {
                        entered.complete(Unit)
                        release.await()
                    }
                    """{"kind":"tm:sys:connection:connectionstats","selfLink":"https://localhost$target&ver=21.1.0.1",
                       "entries":{"row":{"nestedStats":{"entries":{
                           "csClientAddr":{"description":"2001:db8::80%7"},"csClientPort":{"value":4321},
                           "csServerAddr":{"description":"192.0.2.9"},"csServerPort":{"value":443},
                           "ssClientAddr":{"description":"192.0.2.10"},"ssClientPort":{"value":3210},
                           "ssServerAddr":{"description":"198.51.100.10"},"ssServerPort":{"value":${origin.get()}},
                           "csBytesIn":{"value":18446744073709551615},"protocol":{"value":6}
                       }}}}}"""
                }
                else -> error("Unexpected target ${request.target()}")
            }
            return RestResponse.of(200, mapOf("X-F5-API-Status" to listOf("sampled")), body.encodeToByteArray())
        }
    })
    val driver = RestDriver(device)
    val address = Inet6Address.getByAddress(null,
        byteArrayOf(0x20, 1, 0x0d, 0xb8.toByte(), 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x80.toByte()), -1)
    val query = ConnectionLookup(mapOf(
        ConnectionEnd.CLIENT to EndpointMatch(address, 7u, 4321u),
        ConnectionEnd.ORIGIN to EndpointMatch(port = 8443u),
    ), maxRows = 10)
    val sample = driver.lookupConnections(query)
    val row = sample.connections.single()
    check(sample.device.member == "machineId:lab" && sample.query == query && sample.readStartedAt != null)
    check(sample.warning == "sampled" && row.client.routeDomain == 7u && row.origin?.port == 8443.toUShort())
    check(row.clientLeg.bytesReceived == ULong.MAX_VALUE && row.originLeg.bytesReceived == null && row.ipProtocol == 6.toUByte())

    origin.set(8444)
    check(expect<IntegrityException> { driver.lookupConnections(query) }.code() == "bigip.rest.reply")
    check(requests.get() == 2)
    hold.set(true)
    val lookup = async { driver.lookupConnections(query) }
    try {
        withTimeout(5000) { entered.await() }
        withTimeout(5000) { lookup.cancelAndJoin() }
        check(lookup.isCancelled && requests.get() == 3)
    } finally {
        release.complete(Unit)
    }
}

private suspend fun scopedPersistenceUsesTheProtectedDriver() = coroutineScope {
    val reads = AtomicInteger()
    val hold = AtomicBoolean()
    val entered = CompletableDeferred<Unit>()
    val release = CompletableDeferred<Unit>()
    val exchange = Exchange { request ->
        check(request.method() == "POST" && request.target() == "/mgmt/tm/util/bash")
        val command = (Json.read(request.body().decodeToString()) as Map<*, *>)["utilCmdArgs"] as String
        val output = when {
            "show sys version" in command ->
                "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n"
            "list /cm device recursive self-device base-mac" in command ->
                "cm device /Common/a {\n self-device true\n base-mac 02:00:00:00:00:01\n}\n"
            else -> {
                check("show ltm persistence persist-records pool /Tenant/App/web node-addr 2001:db8::1%0 node-port 8443" in command)
                val read = reads.incrementAndGet()
                if (hold.get()) {
                    entered.complete(Unit)
                    release.await()
                }
                "Sys::Persistent Connections\nTotal records returned: ${if (read == 2) 1 else 0}\n"
            }
        }
        RestResponse.of(200, mapOf("Content-Type" to listOf("application/json")), Json.write(mapOf(
            "kind" to "tm:util:bash:runstate", "commandResult" to (output + "\n__bigip_shell_status=0\n"),
        )).encodeToByteArray())
    }
    val connection = Connection.shellOverRest(Connection.exchange(exchange, verifiesTls = true))
    Adaptor.open(mapOf("east-a" to TmshDriver(connection))).use { adaptor ->
        val device = adaptor.device("east-a")
        val query = PersistenceQuery.PoolMember("/Tenant/App/web", Address.parse("2001:db8::1%0"), 8443u)
        val start = Instant.now()
        val count = device.persistenceCount(query)
        check(count.query == query && count.records == 0uL)
        check(count.device.member == "baseMac:02:00:00:00:00:01" && count.device.version == "21.1.0.4")
        check(!count.readStartedAt.isBefore(start) && !count.readStartedAt.isAfter(Instant.now()))
        check(expect<IntegrityException> { device.persistenceCount(query) }.code() == "bigip.persistence.reply")
        hold.set(true)
        val reading = async { device.persistenceCount(query) }
        try {
            withTimeout(5000) { entered.await() }
            withTimeout(5000) { reading.cancelAndJoin() }
            check(reading.isCancelled && reads.get() == 3)
        } finally {
            release.complete(Unit)
        }
    }
}

fun main() = runBlocking {
    provisionedLogsKeepTypedEvidence()
    anAs3DraftIsLocalAndComparisonNeedsAnAs3Route()
    aRestDriverProjectsRunningInventory()
    cancellingInspectionStopsTheWait()
    aRestDriverReadsRrdHistory()
    tmshOverBashRequiresNativeSsh()
    filteredConnectionsUseNativeRest()
    scopedPersistenceUsesTheProtectedDriver()
    aLoadAndATransactionBlock()
    aNamedEntryIsAddedOrDeleted()
    anAdoptionClaimsAndBlocksAnotherOwner()
    aListOfDriversReadsAndWritesThroughItsFirstDriver()
    aComposedDriverKeepsEarlierReadsOnlyWhenAsked()
    statisticsUseTheViewAndTheConfiguredTmctlDriver()
    aPreparedTransactionSwitchesOnCommitOrStops()
    anOwnerThatTrafficUsesChangesByCopyOrInPlace()
    aSuspendDriverCarriesASecret()
    theInputsOfAnIappGiveAWarning()
    anArchiveResolvesItsPassphraseOnlyForAnEncryptedRead()
    aCancellationStopsOnlyTheWait()
    aCancellationBeforeTheAdmissionEndsTheRequest()
    fixture().use { lab ->
        val driver = Forward(lab)
        Adaptor.open(mapOf("east-a" to RestDriver(Connection.exchange(driver)))).use { adaptor ->
            val device = adaptor.device("east-a")
            val pool = device.key("ltm/pool", POOL)
            device.transaction("job") {
                set(pool, ratioPath(WEB2), 4L)
                driver.arm(write = true)
                val job = launch { commit() }
                driver.holding.await()
                job.cancel()
                job.join()
                check(job.isCancelled)
                driver.release()
                check(waitForRun(this).outcome().committed && ratio(lab, WEB2) == 4L && lab.commits() == 1)
            }
        }
    }
    println("kotlin adaptor: ok")
}
