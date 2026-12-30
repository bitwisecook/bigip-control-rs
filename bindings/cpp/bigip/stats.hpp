// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_BINDING_STATS_HPP
#define BIGIP_BINDING_STATS_HPP

#include "control.hpp"
#include "tls.hpp"
#include "../../c/bigip/stats.h"

#include <array>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <utility>
#include <variant>
#include <vector>

namespace bigip::stats {

/** A literal address and port, with an explicit route domain for input. */
struct TcpEndpoint {
    std::string address;
    std::uint16_t port;
    std::optional<std::uint32_t> route_domain;
};

/** The two client-side endpoints of the lookup. */
struct TcpTuple {
    TcpEndpoint client;
    TcpEndpoint listener;
};

/** The enrolled physical member, running TMOS version and build. */
struct TcpIdentity {
    std::string member;
    std::string version;
    std::string build;
};

/** A reviewed floating group and the full CM paths of its members. */
struct TcpOwnerScope {
    std::string group;
    std::string local;
    std::vector<std::string> members;
};

/** Exact LTM virtual server and virtual address. An empty owner selects the local-only group. */
struct TcpListenerScope {
    std::string virtual_server;
    std::string virtual_address;
    std::optional<TcpOwnerScope> owner;
};

/** One matching row. The server-side endpoints are independent. */
struct TcpConnection {
    TcpTuple client_side;
    std::optional<TcpEndpoint> translated_source;
    std::optional<TcpEndpoint> origin;
};

/** The exact query returned no rows. */
struct TcpAbsent {};

/** The exact query returned more than one row. */
struct TcpAmbiguous {
    std::size_t count;
};

/** Unix time with nanosecond precision. Seconds round down for negative fractional times. */
struct TcpSampleTime {
    std::int64_t seconds;
    std::uint32_t nanoseconds;
};

/** A complete, owned sample. */
struct TcpSample {
    TcpIdentity device;
    TcpTuple query;
    TcpSampleTime observed_at;
    std::variant<TcpAbsent, TcpConnection, TcpAmbiguous> result;
};

/** A direct TLS probe whose client-side tuple will be attributed to the listener. */
struct TlsListenerProbe {
    std::string endpoint; /**< Literal socket address with port. */
    std::string verification_name; /**< DNS name verified in either SNI mode. */
    tls::Sni sni; /**< Whether the client sends the verification name as SNI. */
    std::uint32_t route_domain; /**< Reviewed BIG-IP route domain. */
    std::vector<std::uint8_t> ca_pem; /**< Explicit PEM CA roots. */
    std::chrono::milliseconds timeout; /**< Limit for handshake and management reads. */
    std::optional<std::array<std::uint8_t, 32>> leaf_sha256 = std::nullopt; /**< Optional serving leaf pin. */
};

/** Owned TLS and TCP evidence captured on the same connection. */
struct TlsListenerObservation {
    tls::HandshakeObservation handshake; /**< Verified serving leaf and trust evidence. */
    tls::SocketEndpoint local; /**< Actual source socket endpoint. */
    tls::SocketEndpoint peer; /**< Actual destination socket endpoint. */
    TcpSample sample; /**< Unique protected TCP match. */
};

/** Reads exact TCP tuples through one native tmsh connection pinned to the enrolled member. */
class TcpSampler {
public:
    /** Retains the management connection. Construction sends no requests. */
    TcpSampler(transport::Connection connection, TcpIdentity enrolled)
        : connection_(std::move(connection)), enrolled_(std::move(enrolled)) {}

    /** Read the exact tuple and verify physical identity on both sides of the lookup. */
    TcpSample exact(const TcpTuple &query, const RequestOptions &options = {}) const {
        return read(query, {BIGIP_TCP_SCOPE_EXACT, nullptr, nullptr, nullptr}, options);
    }

    /** Also check the reviewed floating group on the protected management connection. */
    TcpSample owned(const TcpTuple &query, const TcpOwnerScope &scope,
                    const RequestOptions &options = {}) const {
        const Owner owner(scope);
        return read(query, {BIGIP_TCP_SCOPE_OWNER, &owner.input, nullptr, nullptr}, options);
    }

    /** Also verify the exact named listener and its local-only or floating ownership. */
    TcpSample listener(const TcpTuple &query, const TcpListenerScope &scope,
                       const RequestOptions &options = {}) const {
        const Listener binding(scope);
        return read(query, binding.input, options);
    }

    /** Verify TLS and collect one protected TCP match before closing the same socket. */
    TlsListenerObservation observe_tls_listener(const TlsListenerProbe &probe, const TcpListenerScope &scope,
                                                const RequestOptions &options = {}) const {
        const auto endpoint = detail::c_text(probe.endpoint);
        const auto name = detail::c_text(probe.verification_name);
        if (probe.timeout.count() < 1) throw std::invalid_argument("TLS timeout must be at least one millisecond");
        const auto pin = probe.leaf_sha256 ? bigip_bytes{probe.leaf_sha256->data(), probe.leaf_sha256->size()}
                                         : bigip_bytes{};
        const bigip_tls_listener_probe input{endpoint.c_str(), name.c_str(), static_cast<std::uint32_t>(probe.sni),
            probe.route_domain, {probe.ca_pem.data(), probe.ca_pem.size()}, pin,
            static_cast<std::uint64_t>(probe.timeout.count())};
        const Identity identity(enrolled_);
        const Listener binding(scope);
        bigip_tls_listener_sample *raw = nullptr;
        detail::Raw::run(options, [&](const bigip_providers *providers, const bigip_call *call,
                                      bigip_error **error) {
            return bigip_connection_observe_tls_listener(connection_.connection_.get(), providers, &identity.input,
                                                          &binding.input, &input, call, &raw, error);
        });
        const std::unique_ptr<bigip_tls_listener_sample, decltype(&bigip_tls_listener_sample_free)>
            observation(raw, bigip_tls_listener_sample_free);
        bigip_tls_listener_summary summary{};
        if (!bigip_tls_listener_sample_get_summary(observation.get(), &summary) ||
            !summary.tls.local.ip || !summary.tls.peer.ip) {
            throw std::logic_error("The BIG-IP TLS listener observation has no socket summary");
        }
        return {tls::handshake_detail::copy(summary.tls.handshake),
                {summary.tls.local.ip, summary.tls.local.port, summary.tls.local.scope_id},
                {summary.tls.peer.ip, summary.tls.peer.port, summary.tls.peer.scope_id},
                sample_value(summary.tcp)};
    }

private:
    struct Owner {
        std::string group;
        std::string local;
        std::vector<std::string> members;
        std::vector<const char *> pointers;
        bigip_tcp_owner_scope input{};

        explicit Owner(const TcpOwnerScope &value)
            : group(detail::c_text(value.group)), local(detail::c_text(value.local)) {
            members.reserve(value.members.size());
            pointers.reserve(value.members.size());
            for (const auto &name : value.members) members.push_back(detail::c_text(name));
            for (const auto &name : members) pointers.push_back(name.c_str());
            input = {group.c_str(), local.c_str(), pointers.data(), pointers.size()};
        }
    };

    struct Identity {
        std::string member, version, build;
        bigip_tcp_identity input;

        explicit Identity(const TcpIdentity &value)
            : member(detail::c_text(value.member)), version(detail::c_text(value.version)),
              build(detail::c_text(value.build)), input{member.c_str(), version.c_str(), build.c_str()} {}
    };

    struct Listener {
        std::string server, address;
        std::optional<Owner> owner;
        bigip_tcp_scope input;

        explicit Listener(const TcpListenerScope &scope)
            : server(detail::c_text(scope.virtual_server)), address(detail::c_text(scope.virtual_address)),
              input{BIGIP_TCP_SCOPE_LOCAL_LISTENER, nullptr, server.c_str(), address.c_str()} {
            if (scope.owner) {
                owner.emplace(*scope.owner);
                input.kind = BIGIP_TCP_SCOPE_FLOATING_LISTENER;
                input.owner = &owner->input;
            }
        }
    };

    static bigip_tcp_endpoint endpoint_input(const TcpEndpoint &value, const std::string &address) {
        return {address.c_str(), value.route_domain.value_or(0), value.port, value.route_domain.has_value()};
    }

    static TcpEndpoint endpoint_value(const bigip_tcp_endpoint &value) {
        if (!value.address) throw std::logic_error("The BIG-IP TCP sample is missing an endpoint");
        return {value.address, value.port,
                value.has_route_domain ? std::optional<std::uint32_t>{value.route_domain} : std::nullopt};
    }

    static TcpTuple tuple_value(const bigip_tcp_tuple &value) {
        return {endpoint_value(value.client), endpoint_value(value.listener)};
    }

    static std::optional<TcpEndpoint> optional_endpoint(const bigip_tcp_endpoint &value) {
        return value.address ? std::optional<TcpEndpoint>{endpoint_value(value)} : std::nullopt;
    }

    TcpSample read(const TcpTuple &query, const bigip_tcp_scope &scope, const RequestOptions &options) const {
        const Identity identity(enrolled_);
        const auto client = detail::c_text(query.client.address);
        const auto listener = detail::c_text(query.listener.address);
        const bigip_tcp_tuple tuple{endpoint_input(query.client, client), endpoint_input(query.listener, listener)};
        bigip_tcp_sample *raw = nullptr;
        detail::Raw::run(options, [&](const bigip_providers *providers, const bigip_call *call,
                                      bigip_error **error) {
            return bigip_connection_read_tcp(connection_.connection_.get(), providers, &identity.input,
                                             &tuple, &scope, call, &raw, error);
        });
        const std::unique_ptr<bigip_tcp_sample, decltype(&bigip_tcp_sample_free)> sample(raw, bigip_tcp_sample_free);
        return sample_value(sample.get());
    }

    static TcpSample sample_value(const bigip_tcp_sample *sample) {
        bigip_tcp_sample_summary summary{};
        if (!bigip_tcp_sample_get_summary(sample, &summary)) {
            throw std::logic_error("The BIG-IP TCP sample has no summary");
        }
        TcpSample result{{summary.device.member, summary.device.version, summary.device.build},
                         tuple_value(summary.query),
                         {summary.observed_at.seconds, summary.observed_at.nanoseconds}, TcpAbsent{}};
        switch (summary.match) {
        case BIGIP_TCP_MATCH_ABSENT:
            break;
        case BIGIP_TCP_MATCH_AMBIGUOUS:
            result.result = TcpAmbiguous{summary.count};
            break;
        case BIGIP_TCP_MATCH_UNIQUE: {
            bigip_tcp_connection_row row{};
            if (!bigip_tcp_sample_get_row(sample, &row)) {
                throw std::logic_error("The BIG-IP TCP sample has no unique row");
            }
            result.result = TcpConnection{tuple_value(row.client_side), optional_endpoint(row.translated_source),
                                          optional_endpoint(row.origin)};
            break;
        }
        default:
            throw std::logic_error("The BIG-IP TCP sample has an invalid outcome");
        }
        return result;
    }

    transport::Connection connection_;
    TcpIdentity enrolled_;
};

}
#endif
