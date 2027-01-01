// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_BINDING_TLS_ROLLOUT_HPP
#define BIGIP_BINDING_TLS_ROLLOUT_HPP

#include "control.hpp"
#include "../../c/bigip/tls_rollout.h"

#include <cstdint>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

/**
 * @file
 * In-process verification of configured and served certificate evidence.
 */

/** In-process evaluation of independent TLS rollout evidence. */
namespace bigip::tls::rollout {

/** How the listener selects a certificate. */
enum class Selector : std::uint32_t {
    sni = BIGIP_TLS_SELECTOR_SNI,
    default_profile = BIGIP_TLS_SELECTOR_DEFAULT_PROFILE,
    irule = BIGIP_TLS_SELECTOR_IRULE,
    ltm_policy = BIGIP_TLS_SELECTOR_LTM_POLICY,
};

/** The physical member, fully qualified listener and selection path. */
struct ServingPath {
    std::string member;
    std::string listener;
    Selector selector;
    std::optional<std::string> selector_object; /**< Reviewed iRule or LTM policy path. */
    std::optional<std::string> server_name; /**< SNI when sent. */
};

/** Exact identity of one certificate leaf. Digests are SHA-256 hexadecimal text. */
struct LeafIdentity {
    std::string serial; /**< Normalised hexadecimal serial without a prefix. */
    std::string sha256;
};

/** Reviewed selection inputs and probe trust policy. */
struct RequiredSelection {
    ServingPath path;
    std::string selector_digest;
    std::string verification_name;
    std::string trust_revision;
};

/** Approved issuance and selector scope. All times are whole Unix seconds. */
struct Rollout {
    std::string generation;
    std::string scope_revision;
    LeafIdentity expected_leaf;
    std::uint64_t evidence_not_before;
    std::uint64_t leaf_expires_at;
    std::uint64_t max_evidence_age;
    std::vector<RequiredSelection> required;
};

/** Independent configuration readback for one path. */
struct ConfiguredSelection {
    ServingPath path;
    std::uint64_t observed_at;
    std::optional<std::string> selector_digest;
    std::optional<LeafIdentity> leaf;
};

/** Configuration inventory observed for the approved scope. */
struct ConfiguredInventory {
    std::string scope_revision;
    bool complete;
    std::vector<ConfiguredSelection> selections;
};

/** Independent handshake evidence for one physical selection path. */
struct HandshakeProof {
    std::string generation;
    std::string scope_revision;
    ServingPath path;
    std::optional<std::string> serving_member;
    std::uint64_t observed_at;
    bool fresh_handshake;
    std::optional<LeafIdentity> leaf;
    std::optional<std::string> selector_digest;
    bool chain_verified;
    std::optional<std::string> trust_revision;
    std::optional<std::string> verified_name;
};

/** Fleet-level reasons to withhold completion. */
enum class ScopeHold : std::uint32_t {
    unknown = 0,
    empty = BIGIP_TLS_SCOPE_EMPTY,
    invalid = BIGIP_TLS_SCOPE_INVALID,
    outside_validity = BIGIP_TLS_SCOPE_OUTSIDE_VALIDITY,
    incomplete_inventory = BIGIP_TLS_SCOPE_INCOMPLETE_INVENTORY,
    revision_changed = BIGIP_TLS_SCOPE_REVISION_CHANGED,
    unexpected_selection = BIGIP_TLS_SCOPE_UNEXPECTED_SELECTION,
};

/** Verification outcome for an individual approved selection. */
enum class SelectionStatus : std::uint32_t {
    unknown = 0,
    absent_configuration = BIGIP_TLS_SELECTION_ABSENT_CONFIGURATION,
    ambiguous_configuration = BIGIP_TLS_SELECTION_AMBIGUOUS_CONFIGURATION,
    stale_configuration = BIGIP_TLS_SELECTION_STALE_CONFIGURATION,
    unverified_selector = BIGIP_TLS_SELECTION_UNVERIFIED_SELECTOR,
    changed_selector = BIGIP_TLS_SELECTION_CHANGED_SELECTOR,
    unknown_configured_leaf = BIGIP_TLS_SELECTION_UNKNOWN_CONFIGURED_LEAF,
    wrong_configured_leaf = BIGIP_TLS_SELECTION_WRONG_CONFIGURED_LEAF,
    missing_handshake = BIGIP_TLS_SELECTION_MISSING_HANDSHAKE,
    unbound_handshake = BIGIP_TLS_SELECTION_UNBOUND_HANDSHAKE,
    stale_handshake = BIGIP_TLS_SELECTION_STALE_HANDSHAKE,
    ambiguous_handshake = BIGIP_TLS_SELECTION_AMBIGUOUS_HANDSHAKE,
    handshake_not_fresh = BIGIP_TLS_SELECTION_HANDSHAKE_NOT_FRESH,
    unverified_member = BIGIP_TLS_SELECTION_UNVERIFIED_MEMBER,
    unverified_trust = BIGIP_TLS_SELECTION_UNVERIFIED_TRUST,
    unknown_served_leaf = BIGIP_TLS_SELECTION_UNKNOWN_SERVED_LEAF,
    wrong_served_leaf = BIGIP_TLS_SELECTION_WRONG_SERVED_LEAF,
    verified = BIGIP_TLS_SELECTION_VERIFIED,
};

/** One result in the order of the reviewed scope. */
struct SelectionVerification {
    ServingPath path;
    SelectionStatus status;
};

/** An owned verification that can outlive all inputs. */
struct Verification {
    std::string generation;
    std::string reviewed_scope_revision;
    std::string observed_scope_revision;
    std::uint64_t evaluated_at;
    bool complete;
    std::vector<ScopeHold> scope_holds;
    std::vector<SelectionVerification> selections;
};

/// @cond INTERNAL
namespace detail {

inline const char *input(const std::string &text) {
    if (text.find('\0') != std::string::npos) {
        ::bigip::detail::throw_argument("A TLS rollout text argument contains a NUL byte");
    }
    return text.c_str();
}

inline const char *optional_input(const std::optional<std::string> &text) {
    return text ? input(*text) : nullptr;
}

inline std::optional<std::string> copy_optional(const char *text) {
    return text ? std::optional<std::string>(text) : std::nullopt;
}

inline bigip_tls_serving_path input(const ServingPath &path) {
    return {input(path.member), input(path.listener), static_cast<std::uint32_t>(path.selector),
            optional_input(path.selector_object), optional_input(path.server_name)};
}

inline ServingPath copy(const bigip_tls_serving_path &path) {
    return {path.member, path.listener, static_cast<Selector>(path.selector),
            copy_optional(path.selector_object), copy_optional(path.server_name)};
}

inline bigip_tls_rollout_leaf input(const LeafIdentity &leaf) {
    return {input(leaf.serial), input(leaf.sha256)};
}

inline const bigip_tls_rollout_leaf *input(const std::optional<LeafIdentity> &leaf,
                                           bigip_tls_rollout_leaf &storage) {
    if (!leaf) return nullptr;
    storage = input(*leaf);
    return &storage;
}

inline bigip_tls_rollout_request input(const Rollout &request,
                                      std::vector<bigip_tls_required_selection> &required) {
    required.reserve(request.required.size());
    for (const auto &row : request.required) {
        required.push_back({input(row.path), input(row.selector_digest),
                            input(row.verification_name), input(row.trust_revision)});
    }
    return {input(request.generation), input(request.scope_revision), input(request.expected_leaf),
            request.evidence_not_before, request.leaf_expires_at, request.max_evidence_age,
            required.data(), required.size()};
}

inline HandshakeProof copy(const bigip_tls_handshake_proof &proof) {
    std::optional<LeafIdentity> leaf;
    if (proof.leaf) leaf = LeafIdentity{proof.leaf->serial, proof.leaf->sha256};
    return {proof.generation, proof.scope_revision, copy(proof.path), copy_optional(proof.serving_member),
            proof.observed_at, proof.fresh_handshake, std::move(leaf), copy_optional(proof.selector_digest),
            proof.chain_verified, copy_optional(proof.trust_revision), copy_optional(proof.verified_name)};
}

}
/// @endcond

/** Reconcile the scoped configuration with the independent TLS receipts without I/O.
 *
 * A successfully evaluated hold returns complete=false.
 * @throws bigip::error For malformed input or a library failure.
 */
inline Verification verify_rollout(const Rollout &request, const ConfiguredInventory &inventory,
                                   const std::vector<HandshakeProof> &proofs, std::uint64_t now) {
    std::vector<bigip_tls_required_selection> required;
    const auto approval = detail::input(request, required);
    std::vector<bigip_tls_rollout_leaf> installed_leaves(inventory.selections.size());
    std::vector<bigip_tls_configured_selection> installed;
    installed.reserve(inventory.selections.size());
    for (const auto &row : inventory.selections) {
        installed.push_back({detail::input(row.path), row.observed_at, detail::optional_input(row.selector_digest),
                             detail::input(row.leaf, installed_leaves[installed.size()])});
    }
    std::vector<bigip_tls_rollout_leaf> served_leaves(proofs.size());
    std::vector<bigip_tls_handshake_proof> handshakes;
    handshakes.reserve(proofs.size());
    for (const auto &row : proofs) {
        handshakes.push_back({detail::input(row.generation), detail::input(row.scope_revision),
                              detail::input(row.path), detail::optional_input(row.serving_member),
                              row.observed_at, row.fresh_handshake,
                              detail::input(row.leaf, served_leaves[handshakes.size()]),
                              detail::optional_input(row.selector_digest), row.chain_verified,
                              detail::optional_input(row.trust_revision), detail::optional_input(row.verified_name)});
    }
    const bigip_tls_configured_inventory observation{detail::input(inventory.scope_revision),
        inventory.complete, installed.data(), installed.size()};
    bigip_tls_rollout_report *raw = nullptr;
    ::bigip::detail::control_call([&](bigip_error **error) {
        return bigip_tls_verify_rollout(&approval, &observation, handshakes.data(), handshakes.size(), now, &raw, error);
    });
    const std::unique_ptr<bigip_tls_rollout_report, decltype(&bigip_tls_rollout_free)>
        report(raw, bigip_tls_rollout_free);
    bigip_tls_rollout_summary summary{};
    if (!bigip_tls_rollout_get_summary(raw, &summary)) {
        throw std::logic_error("Missing BIG-IP TLS rollout summary");
    }
    Verification result{summary.generation, summary.reviewed_scope_revision,
                        summary.observed_scope_revision, summary.evaluated_at, summary.complete, {}, {}};
    const auto holds = bigip_tls_rollout_hold_count(raw);
    result.scope_holds.reserve(holds);
    for (std::size_t i = 0; i < holds; ++i) {
        result.scope_holds.push_back(static_cast<ScopeHold>(bigip_tls_rollout_hold_at(raw, i)));
    }
    const auto selections = bigip_tls_rollout_selection_count(raw);
    result.selections.reserve(selections);
    for (std::size_t i = 0; i < selections; ++i) {
        bigip_tls_selection_verification row{};
        if (!bigip_tls_rollout_selection_at(raw, i, &row)) {
            throw std::logic_error("Invalid BIG-IP TLS rollout selection index");
        }
        result.selections.push_back({detail::copy(row.path), static_cast<SelectionStatus>(row.status)});
    }
    return result;
}

}

#endif
