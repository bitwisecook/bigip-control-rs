// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.profile

import io.github.bitwisecook.bigip.profile.ConnectionLookup as JavaLookup
import io.github.bitwisecook.bigip.profile.ConnectionSample
import java.net.InetAddress
import java.time.Instant
import java.util.Optional
import java.util.OptionalInt
import java.util.OptionalLong
import kotlin.jvm.optionals.getOrNull

/** One endpoint of the client or origin leg. */
enum class ConnectionEnd(internal val java: JavaLookup.End) {
    CLIENT(JavaLookup.End.CLIENT),
    LISTENER(JavaLookup.End.LISTENER),
    TRANSLATED_SOURCE(JavaLookup.End.TRANSLATED_SOURCE),
    ORIGIN(JavaLookup.End.ORIGIN),
}

/** An address match, a port match, or both. Route domains require an address. */
data class EndpointMatch(val ip: InetAddress? = null, val routeDomain: UInt? = null, val port: UShort? = null) {
    internal fun java() = JavaLookup.Match(
        Optional.ofNullable(ip),
        routeDomain?.let { OptionalLong.of(it.toLong()) } ?: OptionalLong.empty(),
        port?.let { OptionalInt.of(it.toInt()) } ?: OptionalInt.empty(),
    )
}

/** A conjunction of endpoint selectors and a positive row budget. */
data class ConnectionLookup(val endpoints: Map<ConnectionEnd, EndpointMatch>, val maxRows: Int) {
    internal fun java() = JavaLookup(endpoints.mapKeys { it.key.java }.mapValues { it.value.java() }, maxRows)
}

/** A reported endpoint. A null domain or port was omitted by the device. */
data class ConnectionEndpoint(val ip: InetAddress, val routeDomain: UInt?, val port: UShort?) {
    internal constructor(socket: ConnectionSample.Socket) : this(
        socket.ip(), socket.routeDomain().longOrNull()?.toUInt(), socket.port().intOrNull()?.toUShort(),
    )
}

/** Unsigned counters of one leg, when reported by the device. */
data class ConnectionLegCounters(
    val bytesReceived: ULong?, val bytesSent: ULong?, val packetsReceived: ULong?, val packetsSent: ULong?,
) {
    internal constructor(counters: ConnectionSample.LegCounters) : this(
        counters.bytesReceived().getOrNull()?.toLong()?.toULong(),
        counters.bytesSent().getOrNull()?.toLong()?.toULong(),
        counters.packetsReceived().getOrNull()?.toLong()?.toULong(),
        counters.packetsSent().getOrNull()?.toLong()?.toULong(),
    )
}

/** The client and origin legs, with null for fields the device did not report. */
data class ConnectionRow(
    val client: ConnectionEndpoint,
    val listener: ConnectionEndpoint,
    val translatedSource: ConnectionEndpoint?,
    val origin: ConnectionEndpoint?,
    val clientLeg: ConnectionLegCounters,
    val originLeg: ConnectionLegCounters,
    val ipProtocol: UByte?,
    val idleSeconds: ULong?,
    val tmm: ULong?,
    val slot: String?,
) {
    internal constructor(connection: ConnectionSample.Connection) : this(
        ConnectionEndpoint(connection.client()),
        ConnectionEndpoint(connection.listener()),
        connection.appliance().getOrNull()?.let(::ConnectionEndpoint),
        connection.origin().getOrNull()?.let(::ConnectionEndpoint),
        ConnectionLegCounters(connection.clientLeg()),
        ConnectionLegCounters(connection.originLeg()),
        connection.ipProtocol().intOrNull()?.toUByte(),
        connection.idleSeconds().getOrNull()?.toLong()?.toULong(),
        connection.tmm().getOrNull()?.toLong()?.toULong(),
        connection.slot().getOrNull(),
    )
}

/** A scoped observation of the connection table on one physical member. */
data class ConnectionLookupSample(
    val device: Member,
    val query: ConnectionLookup,
    val readStartedAt: Instant?,
    val connections: List<ConnectionRow>,
    val warning: String?,
) {
    /** Physical member and software that produced the observation. */
    data class Member(val member: String, val version: String, val build: String)

    internal constructor(result: JavaLookup.Sample) : this(
        result.device().let { Member(it.member(), it.version(), it.build()) },
        ConnectionLookup(
            result.query().endpoints().mapKeys { ConnectionEnd.valueOf(it.key.name) }.mapValues {
                val match = it.value
                EndpointMatch(match.ip().getOrNull(), match.routeDomain().longOrNull()?.toUInt(),
                    match.port().intOrNull()?.toUShort())
            },
            result.query().maxRows(),
        ),
        result.readStartedAt().getOrNull(),
        result.connections().map(::ConnectionRow),
        result.warning().getOrNull(),
    )
}

private fun OptionalInt.intOrNull(): Int? = if (isPresent) asInt else null

private fun OptionalLong.longOrNull(): Long? = if (isPresent) asLong else null
