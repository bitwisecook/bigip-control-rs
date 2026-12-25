// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_AS3_HPP
#define TCL_LSP_BIGIP_BINDING_AS3_HPP

#include "../../c/bigip/as3.h"
#include "control.hpp"
#include "model/kinds.hpp"

#include <array>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

/**
 * @file
 * Deployment of AS3 tenants, and of applications that FAST renders: Device::as3_workload(),
 * Device::fast_render(), Transaction::compare() and Run::temporary_files().
 *
 * AS3 owns the full partition of a tenant, and deletes each object that is there and not in the
 * declaration. A document has a token in place of each secret, such as
 * `{"secret": "probe", "version": "1"}`.
 */

namespace bigip {

/** What a request does with an object. */
enum class TenantEffect { create, change, remove, unrecognised };
constexpr std::array<std::string_view, 3> catalogue_words(TenantEffect) noexcept {
    return {"create", "change", "delete"};
}

/** One object that a request makes, changes or deletes. It has no value. */
struct TenantChange {
    model::Word<TenantEffect> effect;
    std::string kind; /**< The kind, such as `ltm/pool`. */
    std::string path; /**< The full path. */
    std::vector<std::string> properties; /**< The properties that change, with their names in tmsh. */
    /** Only secrets differ. AS3 encrypts a secret again for each request, so the secret can be the same one. */
    bool only_secrets;

    /** The object, for View::find(). */
    Key key() const { return Key(kind, path); }
};

/** What a comparison found for one tenant. */
struct TenantReview {
    std::string tenant;
    std::string version; /**< The version of AS3, such as `3.56.0-10`. */
    std::optional<std::string> lock_key; /**< The key of the stored declaration. */
    std::vector<TenantChange> changes; /**< What the request does. */
    std::vector<TenantChange> drift; /**< How the device differs from the last declaration before the request. */
};

/** What happened to a temporary file. */
enum class TemporaryFileState { removed, left, unrecognised };
constexpr std::array<std::string_view, 2> catalogue_words(TemporaryFileState) noexcept {
    return {"removed", "left"};
}

/** Why a temporary file stays on the device. */
enum class TemporaryFileReason {
    was_there_before,
    other_request,
    no_tenant_in_name,
    in_doubt,
    no_access,
    failed,
    unrecognised
};
constexpr std::array<std::string_view, 6> catalogue_words(TemporaryFileReason) noexcept {
    return {"was-there-before", "other-request", "no-tenant-in-name", "in-doubt", "no-access", "failed"};
}

/** A temporary file that an AS3 deployment made. */
struct TemporaryFile {
    std::string path;
    model::Word<TemporaryFileState> state;
    std::optional<model::Word<TemporaryFileReason>> reason; /**< For a file that stays. */
};

/** An application that FAST rendered. Device::fast_render() gives it. */
class FastApplication {
public:
    /** The name of the template, such as `examples/simple_tcp`. */
    std::string_view template_name() const noexcept { return bigip_fast_application_template(application_.get()); }
    /** The tenant, which is also the partition. */
    std::string_view tenant() const noexcept { return bigip_fast_application_tenant(application_.get()); }
    /** The name of the application in the tenant. */
    std::string_view name() const noexcept { return bigip_fast_application_name(application_.get()); }
    /** The AS3 declaration with only this application, as JSON with a token for each secret. */
    std::string_view declaration() const noexcept {
        return bigip_fast_application_declaration(application_.get());
    }

private:
    friend class Device;
    explicit FastApplication(bigip_fast_application *application) noexcept : application_(application) {}
    detail::Owned<bigip_fast_application, bigip_fast_application_free> application_;
};

namespace detail {
inline std::vector<TenantChange> tenant_changes(const bigip_tenant_change *changes, std::size_t count) {
    std::vector<TenantChange> found;
    for (std::size_t i = 0; i < count; ++i) {
        const auto &one = changes[i];
        found.push_back({model::Word<TenantEffect>(std::string_view(one.effect)), one.kind, one.path,
                         std::vector<std::string>(one.properties, one.properties + one.property_count),
                         one.only_secrets});
    }
    return found;
}
}

inline Transaction Device::as3_workload(std::string_view declaration, std::string_view tenant,
                                        std::string_view owner,
                                        std::optional<std::string_view> request_id) const {
    const auto document = detail::c_text(declaration);
    const auto name = detail::c_text(tenant);
    const auto owner_text = detail::c_text(owner);
    const auto id = detail::c_text(request_id.value_or(""));
    bigip_transaction *tx = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_device_as3_workload(device_.get(), document.c_str(), name.c_str(), owner_text.c_str(),
                                         request_id ? id.c_str() : nullptr, &tx, error);
    });
    return Transaction(tx);
}

inline Transaction Device::as3_retirement(std::string_view tenant, std::string_view owner,
                                          std::optional<std::string_view> request_id) const {
    const auto name = detail::c_text(tenant);
    const auto owner_text = detail::c_text(owner);
    const auto id = detail::c_text(request_id.value_or(""));
    bigip_transaction *tx = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_device_as3_retirement(device_.get(), name.c_str(), owner_text.c_str(),
                                           request_id ? id.c_str() : nullptr, &tx, error);
    });
    return Transaction(tx);
}

inline FastApplication Device::fast_render(std::string_view request, const Call &call) const {
    const auto document = detail::c_text(request);
    bigip_fast_application *application = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_device_fast_render(device_.get(), document.c_str(), call.native(), &application, error);
    });
    return FastApplication(application);
}

inline Transaction Device::fast_workload(const FastApplication &application, std::string_view owner,
                                         std::optional<std::string_view> request_id) const {
    const auto owner_text = detail::c_text(owner);
    const auto id = detail::c_text(request_id.value_or(""));
    bigip_transaction *tx = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_device_fast_workload(device_.get(), application.application_.get(), owner_text.c_str(),
                                          request_id ? id.c_str() : nullptr, &tx, error);
    });
    return Transaction(tx);
}

inline Transaction Device::fast_retirement(std::string_view tenant, std::string_view application,
                                           std::string_view owner,
                                           std::optional<std::string_view> request_id) const {
    const auto tenant_text = detail::c_text(tenant);
    const auto name = detail::c_text(application);
    const auto owner_text = detail::c_text(owner);
    const auto id = detail::c_text(request_id.value_or(""));
    bigip_transaction *tx = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_device_fast_retirement(device_.get(), tenant_text.c_str(), name.c_str(), owner_text.c_str(),
                                            request_id ? id.c_str() : nullptr, &tx, error);
    });
    return Transaction(tx);
}

inline void Transaction::compare(const Call &call) {
    detail::control_call([&](bigip_error **error) {
        return bigip_transaction_compare(tx_.get(), call.native(), error);
    });
}

inline std::vector<TenantReview> Transaction::tenant_reviews() const {
    bigip_tenant_reviews *reviews = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_transaction_tenant_reviews(tx_.get(), &reviews, error);
    });
    const detail::Owned<bigip_tenant_reviews, bigip_tenant_reviews_free> owned(reviews);
    std::vector<TenantReview> found;
    for (std::size_t i = 0; const auto *one = bigip_tenant_reviews_at(reviews, i); ++i) {
        found.push_back({one->tenant, one->version, detail::error_optional(one->lock_key),
                         detail::tenant_changes(one->changes, one->change_count),
                         detail::tenant_changes(one->drift, one->drift_count)});
    }
    return found;
}

inline std::vector<TemporaryFile> Run::temporary_files(const Call &call) const {
    bigip_temporary_files *files = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_run_temporary_files(run_.get(), call.native(), &files, error);
    });
    const detail::Owned<bigip_temporary_files, bigip_temporary_files_free> owned(files);
    std::vector<TemporaryFile> found;
    for (std::size_t i = 0; const auto *one = bigip_temporary_files_at(files, i); ++i) {
        std::optional<model::Word<TemporaryFileReason>> reason;
        if (one->reason) reason.emplace(std::string_view(one->reason));
        found.push_back({one->path, model::Word<TemporaryFileState>(std::string_view(one->state)), std::move(reason)});
    }
    return found;
}

}
#endif
