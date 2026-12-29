// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_BINDING_TLS_HPP
#define BIGIP_BINDING_TLS_HPP

#include "control.hpp"
#include "tls_rollout.hpp"
#include "../../c/bigip/tls.h"

#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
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

}

#endif
