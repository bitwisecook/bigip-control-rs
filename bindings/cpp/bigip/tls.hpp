// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_BINDING_TLS_HPP
#define BIGIP_BINDING_TLS_HPP

#include "control.hpp"
#include "tls_rollout.hpp"
#include "../../c/bigip/tls.h"

#include <algorithm>
#include <array>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <exception>
#include <functional>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <type_traits>
#include <utility>
#include <variant>
#include <vector>

/**
 * @file
 * Configured TLS certificate file evidence.
 */

/** TLS facts derived from configured objects. */
namespace bigip::tls {

/** Unix time with nanosecond precision. Seconds is rounded down for negative fractional times. */
struct Timestamp {
    std::int64_t seconds; /**< Whole seconds since the Unix epoch, rounded down. */
    std::uint32_t nanoseconds; /**< From 0 through 999,999,999. */
};

/** Whether to include the verified DNS name in the TLS SNI extension. */
enum class Sni : std::uint32_t {
    send = BIGIP_TLS_SNI_SEND,
    omit = BIGIP_TLS_SNI_OMIT,
};

/** Owned evidence from one fresh, verified TLS handshake. */
struct HandshakeObservation {
    std::string endpoint;
    std::string verified_name;
    Sni sni;
    Timestamp started_at;
    std::array<std::uint8_t, 32> trust_roots_sha256;
    std::vector<std::uint8_t> leaf_der;
};

/// @cond INTERNAL
namespace handshake_detail {

inline HandshakeObservation copy(const bigip_tls_handshake_summary &summary) {
    if (!summary.endpoint || !summary.verified_name || summary.trust_roots_sha256.length != 32 ||
        !summary.trust_roots_sha256.data || !summary.leaf_der.length || !summary.leaf_der.data) {
        throw std::logic_error("Invalid BIG-IP TLS handshake observation");
    }
    HandshakeObservation result{summary.endpoint, summary.verified_name,
        static_cast<Sni>(summary.sni), {summary.started_at.seconds, summary.started_at.nanoseconds},
        {}, {summary.leaf_der.data, summary.leaf_der.data + summary.leaf_der.length}};
    std::copy_n(summary.trust_roots_sha256.data, result.trust_roots_sha256.size(),
        result.trust_roots_sha256.begin());
    return result;
}

inline HandshakeObservation take(bigip_tls_handshake *raw) {
    const std::unique_ptr<bigip_tls_handshake, decltype(&bigip_tls_handshake_free)>
        observation(raw, bigip_tls_handshake_free);
    bigip_tls_handshake_summary summary{};
    if (!bigip_tls_handshake_get_summary(observation.get(), &summary)) {
        throw std::logic_error("Missing BIG-IP TLS handshake observation");
    }
    return copy(summary);
}

inline void validate_names(const std::string &endpoint, const std::string &verification_name) {
    if (endpoint.find('\0') != std::string::npos || verification_name.find('\0') != std::string::npos) {
        throw std::invalid_argument("TLS endpoint and DNS name cannot contain NUL");
    }
}

} // namespace handshake_detail
/// @endcond

/** Verify the serving certificate against the explicit PEM roots and DNS name.
 * The endpoint is a literal socket address with port. Both modes verify the
 * DNS name. The successful result owns its certificate bytes and root-set
 * fingerprint. Independently establish the physical serving member.
 * @throws bigip::error If the connection or verification fails.
 */
inline HandshakeObservation probe_handshake(const std::string &endpoint,
    const std::string &verification_name, Sni sni, const std::string &ca_pem,
    std::chrono::milliseconds timeout) {
    handshake_detail::validate_names(endpoint, verification_name);
    detail::check_abi();
    const auto limit = timeout.count() > 0 ? static_cast<std::uint64_t>(timeout.count()) : 0;
    const bigip_bytes roots{reinterpret_cast<const std::uint8_t *>(ca_pem.data()), ca_pem.size()};
    bigip_tls_handshake *raw = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_tls_probe_handshake(endpoint.c_str(), verification_name.c_str(),
            static_cast<std::uint32_t>(sni), roots, limit, &raw, error);
    });
    return handshake_detail::take(raw);
}

/** Owned address of one end of the verified socket. */
struct SocketEndpoint {
    std::string ip; /**< Literal IP without the port, route domain or scope suffix. */
    std::uint16_t port; /**< The socket port. */
    std::uint32_t scope_id; /**< The IPv6 interface scope ID, or zero. */
};

/**
 * Access to the verified connection during one inspection callback.
 * Metadata is copied. The native token becomes inactive after the callback,
 * and operations must run on its thread.
 */
class LiveConnection {
public:
    const SocketEndpoint local; /**< Source endpoint used by the client. */
    const SocketEndpoint peer; /**< Destination endpoint reached by the client. */
    const HandshakeObservation observation; /**< Evidence from the same socket. */

    /** Return a positive whole-millisecond budget for external reads. */
    std::chrono::milliseconds remaining() const {
        std::uint64_t value = 0;
        detail::control_call([&](bigip_error **error) {
            return bigip_tls_inspection_remaining_ms(token_, &value, error);
        });
        return std::chrono::milliseconds(value);
    }

    /** Read one chunk, returning zero on end of stream. */
    std::size_t read(std::uint8_t *buffer, std::size_t length) const {
        std::size_t count = 0;
        detail::control_call([&](bigip_error **error) {
            return bigip_tls_inspection_read(token_, buffer, length, &count, error);
        });
        return count;
    }

    /** Write one chunk, returning the number of bytes accepted. */
    std::size_t write(const std::uint8_t *bytes, std::size_t length) const {
        std::size_t count = 0;
        detail::control_call([&](bigip_error **error) {
            return bigip_tls_inspection_write(token_, {bytes, length}, &count, error);
        });
        return count;
    }

    /** Flush any pending TLS output with the same deadline. */
    void flush() const {
        detail::control_call([&](bigip_error **error) {
            return bigip_tls_inspection_flush(token_, error);
        });
    }

private:
    std::uint64_t token_;

    LiveConnection(std::uint64_t token, const bigip_tls_inspection_summary &summary)
        : local{summary.local.ip, summary.local.port, summary.local.scope_id},
          peer{summary.peer.ip, summary.peer.port, summary.peer.scope_id},
          observation(handshake_detail::copy(summary.handshake)), token_(token) {}

    template<class Inspector>
    friend auto with_verified_connection(const std::string &, const std::string &, Sni,
        const std::string &, std::chrono::milliseconds, Inspector &&);
    template<class Inspector>
    friend rollout::HandshakeProof observe_serving(const rollout::Rollout &,
        const rollout::ServingPath &, const std::string &, const std::string &,
        std::chrono::milliseconds, Inspector &&);

};

/**
 * Verify a fresh TLS connection, inspect it synchronously, and close it on
 * return. Return the owned handshake evidence and the inspector's value, or
 * just the handshake evidence for a void inspector. Inspector exceptions are
 * rethrown after closing. A callback that returns after the deadline fails.
 */
template<class Inspector>
auto with_verified_connection(const std::string &endpoint, const std::string &verification_name,
    Sni sni, const std::string &ca_pem, std::chrono::milliseconds timeout, Inspector &&inspect) {
    using Result = std::decay_t<std::invoke_result_t<Inspector &, const LiveConnection &>>;
    using Stored = std::conditional_t<std::is_void_v<Result>, bool, Result>;
    struct State {
        std::remove_reference_t<Inspector> *inspect;
        std::optional<Stored> value;
        std::exception_ptr failure;
    } state{std::addressof(inspect), {}, {}};
    const auto callback = +[](void *context, std::uint64_t token,
                             const bigip_tls_inspection_summary *summary) noexcept -> bool {
        auto &state = *static_cast<State *>(context);
        try {
            const LiveConnection live(token, *summary);
            if constexpr (std::is_void_v<Result>) {
                std::invoke(*state.inspect, live);
            } else {
                state.value.emplace(std::invoke(*state.inspect, live));
            }
            return true;
        } catch (...) {
            state.failure = std::current_exception();
            return false;
        }
    };
    handshake_detail::validate_names(endpoint, verification_name);
    detail::check_abi();
    const auto limit = timeout.count() > 0 ? static_cast<std::uint64_t>(timeout.count()) : 0;
    const bigip_bytes roots{reinterpret_cast<const std::uint8_t *>(ca_pem.data()), ca_pem.size()};
    bigip_tls_handshake *raw = nullptr;
    try {
        detail::control_call([&](bigip_error **error) {
            return bigip_tls_inspect_handshake(endpoint.c_str(), verification_name.c_str(),
                static_cast<std::uint32_t>(sni), roots, limit, callback, &state, &raw, error);
        });
    } catch (...) {
        if (state.failure) std::rethrow_exception(state.failure);
        throw;
    }
    auto observation = handshake_detail::take(raw);
    if constexpr (std::is_void_v<Result>) {
        return observation;
    } else {
        return std::pair{std::move(observation), std::move(state.value.value())};
    }
}

/** Independent member and selector evidence for the live socket. */
struct ServingAttribution {
    std::optional<std::string> member; /**< Physical member verified by the inspector. */
    std::optional<std::string> selector_digest; /**< Revision independently read for the selector. */
};

/** The trust revision to record for these approved PEM CA roots. */
inline std::string serving_trust_revision(const std::string &ca_pem) {
    detail::check_abi();
    const bigip_bytes roots{reinterpret_cast<const std::uint8_t *>(ca_pem.data()), ca_pem.size()};
    char *raw = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_tls_serving_trust_revision(roots, &raw, error);
    });
    const std::unique_ptr<char, decltype(&bigip_text_free)> revision(raw, bigip_text_free);
    return revision.get();
}

/**
 * Collect an owned rollout proof through a verified live connection.
 * The synchronous inspector returns independently observed ServingAttribution.
 * Its exceptions propagate after the socket has closed. Pass the receipt and
 * the independent configuration inventory to rollout::verify_rollout().
 */
template<class Inspector>
rollout::HandshakeProof observe_serving(const rollout::Rollout &request,
    const rollout::ServingPath &path, const std::string &endpoint, const std::string &ca_pem,
    std::chrono::milliseconds timeout, Inspector &&inspect) {
    struct State {
        std::remove_reference_t<Inspector> *inspect;
        std::exception_ptr failure;
    } state{std::addressof(inspect), {}};
    const auto callback = +[](void *context, std::uint64_t token,
                             const bigip_tls_inspection_summary *summary) noexcept -> bool {
        auto &state = *static_cast<State *>(context);
        try {
            const LiveConnection live(token, *summary);
            const ServingAttribution attribution = std::invoke(*state.inspect, live);
            detail::control_call([&](bigip_error **error) {
                return bigip_tls_serving_set_attribution(token,
                    rollout::detail::optional_input(attribution.member),
                    rollout::detail::optional_input(attribution.selector_digest), error);
            });
            return true;
        } catch (...) {
            state.failure = std::current_exception();
            return false;
        }
    };
    detail::check_abi();
    std::vector<bigip_tls_required_selection> required;
    const auto approval = rollout::detail::input(request, required);
    const auto selected = rollout::detail::input(path);
    const auto limit = timeout.count() > 0 ? static_cast<std::uint64_t>(timeout.count()) : 0;
    const bigip_bytes roots{reinterpret_cast<const std::uint8_t *>(ca_pem.data()), ca_pem.size()};
    bigip_tls_serving_receipt *raw = nullptr;
    try {
        detail::control_call([&](bigip_error **error) {
            return bigip_tls_observe_serving(&approval, &selected, rollout::detail::input(endpoint),
                roots, limit, callback, &state, &raw, error);
        });
    } catch (...) {
        if (state.failure) std::rethrow_exception(state.failure);
        throw;
    }
    const std::unique_ptr<bigip_tls_serving_receipt, decltype(&bigip_tls_serving_receipt_free)>
        receipt(raw, bigip_tls_serving_receipt_free);
    bigip_tls_handshake_proof proof{};
    bigip_tls_rollout_leaf leaf{};
    if (!bigip_tls_serving_receipt_get(receipt.get(), &proof, &leaf)) {
        throw std::logic_error("Missing BIG-IP TLS serving receipt");
    }
    return rollout::detail::copy(proof);
}

/** The reason the expiry value is unavailable. */
enum class ExpiryState : std::uint32_t {
    presence_unknown = BIGIP_CERTIFICATE_PRESENCE_UNKNOWN,
    unread = BIGIP_CERTIFICATE_EXPIRY_UNREAD,
    missing = BIGIP_CERTIFICATE_EXPIRY_MISSING,
    invalid = BIGIP_CERTIFICATE_EXPIRY_INVALID,
    out_of_range = BIGIP_CERTIFICATE_EXPIRY_OUT_OF_RANGE,
    unavailable = BIGIP_CERTIFICATE_EXPIRY_UNAVAILABLE,
};

/** The source reason for unread values or unknown presence. */
enum class UnreadReason : std::uint32_t {
    not_requested = BIGIP_CERTIFICATE_NOT_REQUESTED,
    not_visible = BIGIP_CERTIFICATE_NOT_VISIBLE,
    truncated = BIGIP_CERTIFICATE_TRUNCATED,
    unsupported = BIGIP_CERTIFICATE_UNSUPPORTED,
    failed = BIGIP_CERTIFICATE_READ_FAILED,
};

/** The reason a configured object cannot supply an expiry. */
struct ExpiryUnavailable {
    ExpiryState state; /**< Availability classification. */
    std::optional<UnreadReason> unread_reason; /**< Source reason when supplied. */
    std::optional<std::string> detail; /**< Diagnostic when a read failed. */
};

/** Expiry at file scope, which can differ from per-certificate details within a bundle. */
struct CertificateFileExpiry {
    Key key; /**< Configured file object key. */
    std::variant<Timestamp, ExpiryUnavailable> expires; /**< Expiry or a typed unavailable state. */
};

/** A source refused the certificate file inventory. */
struct Refusal {
    std::string class_name; /**< Error class. */
    std::string code; /**< Error code. */
    std::string message; /**< Source diagnostic. */
};

/** An owned projection of a single view. */
struct CertificateExpiryInventory {
    std::string authority; /**< Authority of the loaded view. */
    std::optional<Timestamp> read_at; /**< Oldest answer time if known. */
    bool complete; /**< All partitions covered without a refusal. */
    std::optional<Refusal> refusal; /**< Source refusal, if recorded. */
    std::vector<CertificateFileExpiry> files; /**< Present and unresolved files in key order. */
};

/** Projects configured certificate file expiry without I/O.
 * @throws bigip::error If the view cannot be projected.
 */
inline CertificateExpiryInventory certificate_expiry_inventory(const View &view) {
    bigip_certificate_expiry *raw = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_view_certificate_expiry(detail::Handles::of(view), &raw, error);
    });
    const std::unique_ptr<bigip_certificate_expiry, decltype(&bigip_certificate_expiry_free)>
        native(raw, bigip_certificate_expiry_free);
    CertificateExpiryInventory result{bigip_certificate_expiry_authority(raw), std::nullopt,
        bigip_certificate_expiry_complete(raw), std::nullopt, {}};
    bigip_certificate_timestamp read_at{};
    if (bigip_certificate_expiry_read_at(raw, &read_at)) {
        result.read_at = Timestamp{read_at.seconds, read_at.nanoseconds};
    }
    bigip_certificate_expiry_refusal_record refusal{};
    if (bigip_certificate_expiry_refusal(raw, &refusal)) {
        result.refusal = Refusal{refusal.class_name, refusal.code, refusal.message};
    }
    const auto count = bigip_certificate_expiry_count(raw);
    result.files.reserve(count);
    for (std::size_t i = 0; i < count; ++i) {
        bigip_certificate_expiry_row row{};
        if (!bigip_certificate_expiry_at(raw, i, &row)) {
            throw std::logic_error("Invalid BIG-IP certificate expiry row index");
        }
        Key key(detail::Handles::key(row.key));
        if (row.state == BIGIP_CERTIFICATE_EXPIRES) {
            result.files.push_back({std::move(key), Timestamp{row.expires.seconds, row.expires.nanoseconds}});
        } else {
            ExpiryUnavailable unavailable{static_cast<ExpiryState>(row.state), std::nullopt, std::nullopt};
            if (row.unread_reason != BIGIP_CERTIFICATE_NO_UNREAD_REASON) {
                unavailable.unread_reason = static_cast<UnreadReason>(row.unread_reason);
            }
            if (row.reason_detail) unavailable.detail = row.reason_detail;
            result.files.push_back({std::move(key), std::move(unavailable)});
        }
    }
    return result;
}

/** Public key metadata reported for a readable certificate. */
struct PublicKey {
    std::string algorithm;
    std::uint32_t bits;
    std::optional<std::string> curve;
};

/** A certificate at a one-based position in a configured file. */
struct Certificate {
    std::string path;
    std::size_t position;
    std::string subject;
    std::string issuer;
    Timestamp expires;
    PublicKey key;
};

/** A present certificate file without per-certificate facts. */
struct UnreadCertificate {
    std::string path;
    std::string reason;
};

/** Owned certificate findings from a view. Coverage belongs to the source view. */
struct CertificateFindings {
    std::vector<Certificate> certificates;
    std::vector<UnreadCertificate> unread;
};

/** Project certificate details without I/O. */
inline CertificateFindings certificate_findings(const View &view) {
    bigip_certificate_findings *raw = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_view_certificate_findings(detail::Handles::of(view), &raw, error);
    });
    const std::unique_ptr<bigip_certificate_findings, decltype(&bigip_certificate_findings_free)>
        native(raw, bigip_certificate_findings_free);
    CertificateFindings result;
    const auto count = bigip_certificate_findings_count(raw);
    result.certificates.reserve(count);
    for (std::size_t i = 0; i < count; ++i) {
        bigip_certificate_finding row{};
        if (!bigip_certificate_findings_at(raw, i, &row)) {
            throw std::logic_error("Invalid BIG-IP certificate finding index");
        }
        result.certificates.push_back({row.path, row.position, row.subject, row.issuer,
            {row.expires.seconds, row.expires.nanoseconds},
            {row.key_algorithm, row.key_bits, row.key_curve ?
                std::optional<std::string>(row.key_curve) : std::nullopt}});
    }
    const auto unread = bigip_certificate_findings_unread_count(raw);
    result.unread.reserve(unread);
    for (std::size_t i = 0; i < unread; ++i) {
        bigip_certificate_unread row{};
        if (!bigip_certificate_findings_unread_at(raw, i, &row)) {
            throw std::logic_error("Invalid BIG-IP unread certificate index");
        }
        result.unread.push_back({row.path, row.reason});
    }
    return result;
}

/** The BIG-IP side of a configured SSL profile. */
enum class SslSide { clientside = BIGIP_SSL_CLIENTSIDE, serverside = BIGIP_SSL_SERVERSIDE };

struct CipherSuites { std::string value; };
struct CipherGroup { std::string path; };
using CipherSelection = std::variant<CipherSuites, CipherGroup>;

/** Resolved profile fields. A known empty post-quantum group list means none. */
struct SslProfile {
    std::string path;
    SslSide side;
    std::optional<CipherSelection> ciphers;
    std::optional<std::vector<std::string>> post_quantum_groups;
};

/** Resolve client and server SSL profiles without I/O. */
inline std::vector<SslProfile> ssl_profile_findings(const View &view) {
    bigip_ssl_profile_findings *raw = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_view_ssl_profile_findings(detail::Handles::of(view), &raw, error);
    });
    const std::unique_ptr<bigip_ssl_profile_findings, decltype(&bigip_ssl_profile_findings_free)>
        native(raw, bigip_ssl_profile_findings_free);
    std::vector<SslProfile> result;
    const auto count = bigip_ssl_profile_findings_count(raw);
    result.reserve(count);
    for (std::size_t i = 0; i < count; ++i) {
        bigip_ssl_profile_finding row{};
        if (!bigip_ssl_profile_findings_at(raw, i, &row)) {
            throw std::logic_error("Invalid BIG-IP SSL profile index");
        }
        SslProfile profile{row.path, static_cast<SslSide>(row.side), std::nullopt, std::nullopt};
        if (row.cipher_kind == BIGIP_SSL_CIPHER_SUITES) {
            profile.ciphers = CipherSuites{row.ciphers};
        } else if (row.cipher_kind == BIGIP_SSL_CIPHER_GROUP) {
            profile.ciphers = CipherGroup{row.ciphers};
        }
        if (row.post_quantum_known) {
            auto &groups = profile.post_quantum_groups.emplace();
            groups.reserve(row.post_quantum_count);
            for (std::size_t j = 0; j < row.post_quantum_count; ++j) {
                const auto group = bigip_ssl_profile_findings_group(raw, i, j);
                if (!group) throw std::logic_error("Invalid BIG-IP SSL profile group index");
                groups.emplace_back(group);
            }
        }
        result.push_back(std::move(profile));
    }
    return result;
}

}

#endif
