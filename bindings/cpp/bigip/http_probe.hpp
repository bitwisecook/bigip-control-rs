// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_BINDING_HTTP_PROBE_HPP
#define BIGIP_BINDING_HTTP_PROBE_HPP

#include "tls.hpp"
#include "../../c/bigip/http_probe.h"

#include <algorithm>
#include <array>
#include <chrono>
#include <cstdint>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <variant>
#include <vector>

/** Exact-protocol application evidence from the calling host's network. */
namespace bigip::transport::http {

/** The exact wire protocol to use. */
enum class Protocol : std::uint32_t {
    http10 = BIGIP_HTTP_PROBE_HTTP10,
    http11 = BIGIP_HTTP_PROBE_HTTP11,
    http2 = BIGIP_HTTP_PROBE_HTTP2,
    http3 = BIGIP_HTTP_PROBE_HTTP3,
};

/** The permitted request methods. */
enum class Method : std::uint32_t {
    head = BIGIP_HTTP_PROBE_HEAD,
    get = BIGIP_HTTP_PROBE_GET,
};

/** Cleartext transport. */
struct Plain {};

/** Verify the authority's certificate and optional exact leaf fingerprint. */
struct Tls {
    std::string ca_pem; /**< Exclusive roots. Empty uses the bundled public Web PKI roots. */
    std::optional<std::array<std::uint8_t, 32>> leaf_sha256;
};

/** One application request configured by the calling vantage. */
struct Request {
    std::string vantage;
    std::string scope_revision;
    std::string endpoint; /**< Literal socket address with port. */
    std::string authority; /**< HTTP authority and TLS verification name. */
    std::string resource = "/"; /**< Origin-form path and optional query. */
    std::optional<std::string> http_host; /**< Optional HTTP/1.x Host override. */
    Protocol protocol = Protocol::http11;
    Method method = Method::head;
    std::variant<Plain, Tls> trust = Tls{};
    std::chrono::milliseconds timeout{5000};
};

/** Trust evidence from the actual response socket. */
struct Verified {
    std::string name;
    std::array<std::uint8_t, 32> leaf_sha256;
    std::optional<std::array<std::uint8_t, 32>> roots_sha256;
};

/** Exact monotonic duration from probe start to receipt of the complete headers. */
struct HeaderLatency {
    std::uint64_t seconds;
    std::uint32_t nanoseconds;
};

/** Owned response evidence. */
struct Evidence {
    std::string vantage;
    std::string scope_revision;
    std::string endpoint;
    std::string authority;
    std::string resource;
    std::optional<std::string> http_host;
    std::string peer;
    std::optional<std::string> local;
    tls::Timestamp started_at;
    HeaderLatency headers_elapsed;
    Protocol requested_protocol;
    Protocol observed_protocol;
    Method method;
    std::variant<Plain, Verified> trust;
    std::uint16_t status;
    std::vector<std::pair<std::string, std::string>> headers;
};

/// @cond INTERNAL
namespace probe_detail {

inline bigip_bytes borrow(std::string_view value) {
    return {reinterpret_cast<const std::uint8_t *>(value.data()), value.size()};
}

inline std::string copy(bigip_bytes value) {
    if (!value.length) {
        return {};
    }
    if (!value.data) {
        throw std::logic_error("Missing native HTTP probe text");
    }
    return {reinterpret_cast<const char *>(value.data), value.length};
}

inline std::optional<std::string> optional_text(bigip_bytes value) {
    if (!value.length) {
        return std::nullopt;
    }
    return copy(value);
}

inline std::array<std::uint8_t, 32> digest(bigip_bytes value) {
    std::array<std::uint8_t, 32> result{};
    if (value.length != result.size() || !value.data) {
        throw std::logic_error("Invalid native HTTP probe fingerprint");
    }
    std::copy_n(value.data, result.size(), result.begin());
    return result;
}

inline std::variant<Plain, Verified> trust(const bigip_http_probe_summary &value) {
    if (value.trust == BIGIP_HTTP_PROBE_PLAIN) {
        return Plain{};
    }
    if (value.trust != BIGIP_HTTP_PROBE_TLS) {
        throw std::logic_error("Invalid native HTTP probe trust mode");
    }
    std::optional<std::array<std::uint8_t, 32>> roots;
    if (value.roots_sha256.length) {
        roots = digest(value.roots_sha256);
    }
    return Verified{copy(value.verified_name), digest(value.leaf_sha256), roots};
}

} // namespace probe_detail
/// @endcond

/**
 * Observe a single constrained HEAD or GET in process. All successful HTTP statuses
 * are preserved. Every returned string, header and fingerprint is owned.
 * @throws bigip::error If validation, connectivity, trust or the exchange fails.
 */
inline Evidence observe(const Request &request) {
    detail::check_abi();
    using probe_detail::borrow;
    using probe_detail::copy;
    using probe_detail::optional_text;
    const auto *tls = std::get_if<Tls>(&request.trust);
    const auto pin = tls && tls->leaf_sha256
        ? bigip_bytes{tls->leaf_sha256->data(), tls->leaf_sha256->size()} : bigip_bytes{};
    const auto mode = tls ? BIGIP_HTTP_PROBE_TLS : BIGIP_HTTP_PROBE_PLAIN;
    const auto timeout = request.timeout.count() > 0
        ? static_cast<std::uint64_t>(request.timeout.count()) : 0;
    const bigip_http_probe_request input{
        borrow(request.vantage), borrow(request.scope_revision), borrow(request.endpoint),
        borrow(request.authority), borrow(request.resource),
        borrow(request.http_host ? std::string_view(*request.http_host) : std::string_view{}),
        tls ? borrow(tls->ca_pem) : bigip_bytes{}, pin, timeout,
        static_cast<std::uint32_t>(request.protocol), static_cast<std::uint32_t>(request.method),
        static_cast<std::uint32_t>(mode)};
    bigip_http_probe_evidence *raw = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_http_probe_observe(&input, &raw, error);
    });
    const std::unique_ptr<bigip_http_probe_evidence, decltype(&bigip_http_probe_free)>
        evidence(raw, bigip_http_probe_free);
    bigip_http_probe_summary value{};
    if (!bigip_http_probe_get_summary(evidence.get(), &value)) {
        throw std::logic_error("Missing native HTTP probe evidence");
    }
    Evidence result{
        copy(value.vantage), copy(value.scope_revision), copy(value.endpoint), copy(value.authority),
        copy(value.resource), optional_text(value.http_host), copy(value.peer), optional_text(value.local),
        {value.started_at.seconds, value.started_at.nanoseconds},
        {value.headers_elapsed_seconds, value.headers_elapsed_nanoseconds},
        static_cast<Protocol>(value.requested_protocol), static_cast<Protocol>(value.observed_protocol),
        static_cast<Method>(value.method), probe_detail::trust(value), value.status, {}};
    const auto count = bigip_http_probe_header_count(evidence.get());
    result.headers.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        bigip_bytes name{}, header{};
        if (!bigip_http_probe_get_header(evidence.get(), index, &name, &header)) {
            throw std::logic_error("Missing native HTTP probe header");
        }
        result.headers.emplace_back(copy(name), copy(header));
    }
    return result;
}

} // namespace bigip::transport::http

#endif
