// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.math.BigInteger;
import java.time.Instant;
import java.util.LinkedHashMap;
import java.util.Map;
import io.github.bitwisecook.bigip.Json;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.model.Address;
import io.github.bitwisecook.bigip.profile.ConnectionSample;

/**
 * An attributable count from a verified physical member and running build.
 * @param device physical member and software that produced the observation
 * @param query scope applied to the read
 * @param readStartedAt host time at the beginning of the read
 * @param records unsigned count, without native persistence keys or rows
 */
public record PersistenceCount(ConnectionSample.Device device, PersistenceQuery query,
                               Instant readStartedAt, BigInteger records) {
    static String wire(PersistenceQuery query) {
        var endpoint = new LinkedHashMap<String, Object>();
        endpoint.put("ip", query.address().address().getHostAddress());
        query.address().routeDomain().ifPresent(domain -> endpoint.put("route_domain", domain));
        return Json.write(switch (query) {
            case PersistenceQuery.Client ignored -> Map.of("by", "client", "address", endpoint);
            case PersistenceQuery.Node ignored -> Map.of("by", "node", "address", endpoint);
            case PersistenceQuery.PoolMember member -> Map.of("by", "pool_member", "address", endpoint,
                "pool", member.pool(), "port", member.port());
        });
    }

    static PersistenceCount fromNative(String json, PersistenceQuery expected) {
        try {
            var fields = (Map<?, ?>) Json.readExactIntegers(json);
            var identity = (Map<?, ?>) fields.get("device");
            var time = (Map<?, ?>) fields.get("read_started_at");
            var scope = (Map<?, ?>) fields.get("query");
            var endpoint = (Map<?, ?>) scope.get("address");
            var domain = (BigInteger) endpoint.get("route_domain");
            var ip = Address.parse((String) endpoint.get("ip") + (domain == null ? "" : "%" + domain));
            var query = switch ((String) scope.get("by")) {
                case "client" -> new PersistenceQuery.Client(ip);
                case "node" -> new PersistenceQuery.Node(ip);
                case "pool_member" -> new PersistenceQuery.PoolMember((String) scope.get("pool"), ip,
                    ((BigInteger) scope.get("port")).intValueExact());
                default -> throw new IllegalArgumentException("Unknown persistence scope");
            };
            var member = (String) identity.get("member");
            var version = (String) identity.get("version");
            var build = (String) identity.get("build");
            var seconds = ((BigInteger) time.get("secs_since_epoch")).longValueExact();
            var nanos = ((BigInteger) time.get("nanos_since_epoch")).intValueExact();
            var records = (BigInteger) fields.get("records");
            if (!expected.equals(query) || member.isEmpty() || version.isEmpty() || build.isEmpty()
                || seconds < 0 || nanos < 0 || nanos >= 1_000_000_000
                || records.signum() < 0 || records.bitLength() > 64)
                throw new IllegalArgumentException("Incomplete native persistence evidence");
            return new PersistenceCount(
                new ConnectionSample.Device(member, version, build),
                query, Instant.ofEpochSecond(seconds, nanos), records);
        } catch (RuntimeException invalid) {
            throw BigipException.fromRecord("""
                {"class":"internal","code":"bigip.java.persistence-result","delivery":"answered",
                "message":"The library returned an incomplete persistence count"}
                """);
        }
    }
}
