// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.Json
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.kotlin.adaptor.TlsRollout
import io.github.bitwisecook.bigip.kotlin.adaptor.TlsRollout.Selector
import io.github.bitwisecook.bigip.kotlin.errors.errorClass
import java.nio.file.Files
import java.nio.file.Path
import java.security.MessageDigest
import java.util.HexFormat

private const val name = "checkout.fixture.example"

private data class Snapshot(val revision: String, val proofs: List<Map<*, *>>)

private data class Evidence(
    val request: TlsRollout.Request,
    val inventory: TlsRollout.Inventory,
    val proofs: List<TlsRollout.Handshake>,
    val now: ULong,
)

private fun Map<*, *>.text(key: String) = this[key] as String
private fun Map<*, *>.obj(key: String) = this[key] as Map<*, *>
private fun Map<*, *>.rows(key: String) = (this[key] as List<*>).map { it as Map<*, *> }

private fun digest(value: String): String =
    HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(value.encodeToByteArray()))

// The handoff supplies the serials and observation times. Other proof metadata is synthetic.
private fun leaf(serial: String) = TlsRollout.Leaf(serial, digest(serial))

private fun Map<*, *>.snapshot(label: String): Snapshot {
    val stage = obj(label)
    val revision = stage.obj("coverage").text("inventory_revision")
    check(revision.startsWith("scope-v1:"))
    return Snapshot(revision.removePrefix("scope-v1:"), stage.rows("proofs"))
}

private fun Map<*, *>.path(): TlsRollout.Path {
    val route = when (text("selector")) {
        "sni" -> Selector.Sni
        "no-sni" -> Selector.DefaultProfile
        "irule" -> Selector.IRule("/Common/fixture")
        else -> error("Unexpected recorded selector: ${text("selector")}")
    }
    return TlsRollout.Path(text("device_id"), text("virtual_server"), route,
        serverName = if (route == Selector.DefaultProfile) null else name)
}

private fun evidence(record: Map<*, *>, snapshot: Snapshot, epoch: ULong = 0uL): Evidence {
    val generation = record.text("replacement_serial")
    val trust = digest("fixture trust policy")
    val held = record.snapshot("held")
    val verified = record.snapshot("verified")
    fun time(row: Map<*, *>): ULong = (row["observed_at"] as Long).toULong() + epoch

    val request = TlsRollout.Request(
        generation, held.revision, leaf(generation), held.proofs.minOf(::time), verified.proofs.maxOf(::time) + 1uL,
        120uL, record.rows("initial_selectors").map {
            TlsRollout.Required(it.path(), digest(it.text("selector")), name, trust)
        },
    )
    val configured = snapshot.proofs.map {
        val target = it.obj("selector")
        TlsRollout.Configured(target.path(), time(it), digest(target.text("selector")), leaf(it.text("configured_serial")))
    }
    val observed = snapshot.proofs.zip(configured).map { (raw, config) ->
        TlsRollout.Handshake(generation, snapshot.revision, config.path, config.observedAt, freshHandshake = true,
            chainVerified = true, servingMember = config.path.member, leaf = leaf(raw.text("served_serial")),
            selectorDigest = config.selectorDigest, trustRevision = trust, verifiedName = name)
    }
    return Evidence(request, TlsRollout.Inventory(snapshot.revision, true, configured), observed, snapshot.proofs.maxOf(::time))
}

private fun replay(record: Map<*, *>, count: Int) {
    check(record["one_recovered_order"] == true)
    val (request, inventory, proofs, now) = evidence(record, record.snapshot("held"))
    val held = TlsRollout.verify(request, inventory, proofs, now)
    check(!held.complete && held.scopeHolds.isEmpty() && held.selections.size == count)
    val mismatch = held.selections.single { it.status != TlsRollout.Status.VERIFIED }
    check(mismatch.path.member == "lab2" && mismatch.path.selector == Selector.IRule("/Common/fixture"))
    check(mismatch.status == TlsRollout.Status.WRONG_SERVED_LEAF)

    val (freshRequest, freshInventory, freshProofs, freshAt) = evidence(record, record.snapshot("verified"), 1uL shl 63)
    val verified = TlsRollout.verify(freshRequest, freshInventory, freshProofs, freshAt)
    check(verified.complete && verified.evaluatedAt == freshAt)
    check(verified.reviewedScopeRevision == freshRequest.scopeRevision && verified.observedScopeRevision == freshInventory.scopeRevision)
    check(verified.selections.map { it.path } == freshRequest.required.map { it.path })
    check(verified.selections.all { it.status == TlsRollout.Status.VERIFIED })
    val defaultPaths = verified.selections.filter { it.path.selector == Selector.DefaultProfile }
    check(defaultPaths.size == count - 4 && defaultPaths.all { it.path.serverName == null })
    val expired = TlsRollout.verify(freshRequest, freshInventory, freshProofs, ULong.MAX_VALUE)
    check(expired.evaluatedAt == ULong.MAX_VALUE && TlsRollout.ScopeHold.OUTSIDE_VALIDITY in expired.scopeHolds)
}

private fun holdsAndErrors(record: Map<*, *>) {
    val (request, inventory, proofs, now) = evidence(record, record.snapshot("verified"))
    val partial = TlsRollout.verify(request, inventory.copy(complete = false), proofs.filter {
        it.path.selector != Selector.DefaultProfile
    }, now)
    check(partial.scopeHolds == listOf(TlsRollout.ScopeHold.INCOMPLETE_INVENTORY))
    check(partial.selections.count { it.status == TlsRollout.Status.MISSING_HANDSHAKE } == 2)

    val original = request.required.first()
    val policy = original.path.copy(selector = Selector.LtmPolicy("/Common/policy"))
    val changed = request.copy(required = listOf(original.copy(path = policy)))
    val config = inventory.selections.single { it.path == original.path }.copy(path = policy)
    val handshake = proofs.single { it.path == original.path }.copy(path = policy)
    val policyReport = TlsRollout.verify(changed, inventory.copy(selections = listOf(config)), listOf(handshake), now)
    check(policyReport.complete && policyReport.selections.single().path == policy)

    val malformed = request.copy(expectedLeaf = request.expectedLeaf.copy(sha256 = "wrong"))
    try {
        TlsRollout.verify(malformed, inventory, proofs, now)
        error("Malformed digest accepted")
    } catch (error: BigipException) {
        check(error.errorClass == "invalid")
    }

    val wrongText = request.copy(generation = "order\u0000other")
    try {
        TlsRollout.verify(wrongText, inventory, proofs, now)
        error("Embedded NUL accepted")
    } catch (error: IllegalArgumentException) {
        check(error.message?.contains("Invalid UTF-8") == true)
    }
}

fun main(args: Array<String>) {
    val fixtures = Path.of(args[0], "tls")
    fun record(file: String) = Json.read(Files.readString(fixtures.resolve(file))) as Map<*, *>
    replay(record("fleet-renewal-evidence.json"), 4)
    val defaults = record("fleet-default-sni-evidence.json")
    replay(defaults, 6)
    holdsAndErrors(defaults)
    println("Kotlin fleet TLS: both Offsite records, ULong time, policy selector and typed errors passed")
}
