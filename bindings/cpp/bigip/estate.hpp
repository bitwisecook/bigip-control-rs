// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_ESTATE_HPP
#define TCL_LSP_BIGIP_BINDING_ESTATE_HPP

#include "call.hpp"
#include "model.hpp"
#include "secret.hpp"
#include "transport.hpp"
#include "adaptor.hpp"
#include "../../c/bigip/estate.h"

#include <cstddef>
#include <cstdint>
#include <exception>
#include <initializer_list>
#include <map>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

/**
 * @file
 * Estate layer: previews and rehearsals of an estate, and the secrets that its agents must supply.
 */

namespace bigip {

/** Action that a step must do to the observed object. */
enum class PreviewAction : std::uint32_t {
    create = BIGIP_PREVIEW_CREATE, update = BIGIP_PREVIEW_UPDATE,
    already_satisfied = BIGIP_PREVIEW_ALREADY_SATISFIED, blocked = BIGIP_PREVIEW_BLOCKED
};

/** One step of an estate preview. */
struct FixturePreviewStep {
    PlanObject object; /**< Object to change. */
    PreviewAction action; /**< Action that is necessary. */
    bool activation; /**< True if the step sends traffic to the object. */
    std::vector<PlanObject> prerequisites; /**< Objects that must be ready first. */
    std::string reason; /**< Reason why the step is blocked, or empty. */
};

/** One reason why a deployment is not safe. */
struct FixtureBlocker {
    std::optional<PlanObject> object; /**< Object with the problem. Empty if the reason applies to the full estate. */
    std::string reason; /**< Reason, as text for people. */
};

/** Result of the checks before a fixture deployment. */
struct FixtureCheck {
    std::vector<FixtureBlocker> blockers; /**< All the reasons against the deployment. */

    /** Returns true if there are no blockers. */
    bool ready() const { return blockers.empty(); }
};

/** Phase that the transaction reached. Mode rollback means that the rollback is not complete. */
enum class FixtureMode : std::uint32_t {
    apply = BIGIP_FIXTURE_APPLY, rollback = BIGIP_FIXTURE_ROLLBACK,
    complete = BIGIP_FIXTURE_COMPLETE, rolled_back = BIGIP_FIXTURE_ROLLED_BACK
};

/** State of an observation. Versioned absence is absence with a revision from the authority. */
enum class ObservationState : std::uint32_t {
    unknown = BIGIP_READ_UNKNOWN, present = BIGIP_READ_PRESENT,
    absent = BIGIP_READ_ABSENT, versioned_absent = BIGIP_READ_VERSIONED_ABSENT
};

/** One write that the transaction tried. */
struct FixtureReceipt {
    PlanObject object; /**< Object to change. */
    bool restoring; /**< True if the write puts back an earlier state. */
    bool applied; /**< False if the fixture refused the write. */
};

/** Final state of one object in the fixture. */
struct FixtureObservation {
    PlanObject object; /**< Object. */
    ObservationState state; /**< Examine it before you use the other fields. */
    std::string revision; /**< Revision, or empty. */
    std::optional<std::string> owner; /**< Owner, if the observation names one. */
    bool restorable; /**< True if the configuration is sufficient to put the object back. */
    std::string configuration_json; /**< JSON configuration of an object that is present. */
};

/** Result of a fixture deployment. */
struct FixtureOutcome {
    FixtureMode mode; /**< Phase that the transaction reached. */
    std::string failure; /**< Failure, or empty. */
    std::vector<FixtureReceipt> writes; /**< Writes, in the order that the transaction tried them. */
    std::vector<PlanObject> pending; /**< Objects that the rollback did not put back. */
    std::vector<FixtureObservation> observations; /**< Final state of each object, in dependency order. */
};

namespace detail {

template <typename Result>
auto run_fixture(std::string_view document, const Result *(*run)(bigip_bytes, char **),
                 void (*free)(const Result *)) {
    const auto *bytes = reinterpret_cast<const std::uint8_t *>(document.data());
    char *message = nullptr;
    const auto *native = run({bytes, document.size()}, &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!native) throw std::runtime_error(error ? error.get() : "Cannot run BIG-IP fixture");
    return std::unique_ptr<const Result, decltype(free)>(native, free);
}

inline std::vector<FixturePreviewStep> read_preview(const bigip_estate_preview *preview) {
    std::size_t count{};
    if (!bigip_fixture_preview_count(preview, &count)) throw std::logic_error("Invalid estate preview");
    std::vector<FixturePreviewStep> result;
    result.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        bigip_preview_step step{};
        if (!bigip_fixture_preview_at(preview, index, &step)) throw std::logic_error("Invalid estate preview step");
        FixturePreviewStep value{detail::release_object(step.object), static_cast<PreviewAction>(step.action),
                                 step.activation, {}, detail::release_text(step.reason)};
        value.prerequisites.reserve(step.requires_count);
        for (std::size_t dependency = 0; dependency < step.requires_count; ++dependency) {
            bigip_plan_object object{};
            if (!bigip_fixture_preview_dependency_at(preview, index, dependency, &object)) {
                throw std::logic_error("Invalid preview prerequisite");
            }
            value.prerequisites.push_back(detail::release_object(object));
        }
        result.push_back(std::move(value));
    }
    return result;
}

}

/**
 * @anchor fixture_preview_cpp
 * Compares the manifest and the observations of a fixture document in JSON. It does not connect to
 * a device.
 * See @ref cpp_estate_example for a full program.
 */
inline std::vector<FixturePreviewStep> fixture_preview(std::string_view document) {
    auto preview = detail::run_fixture(document, bigip_fixture_preview, bigip_fixture_preview_free);
    return detail::read_preview(preview.get());
}

/** Read that failed during a preview. */
struct ReadDiagnostic {
    PlanObject object; /**< Object that the library did not read. */
    std::string message; /**< Failure, as text for people. */
    std::optional<std::string> classification; /**< Class of the reply from the device, if there is one. */
    std::optional<std::string> delivery; /**< What is known about the delivery of the request. */
};

/** Estate preview and the reads that failed. */
struct ReaderPreview {
    std::vector<FixturePreviewStep> steps; /**< Steps, in dependency order. */
    std::vector<ReadDiagnostic> diagnostics; /**< Reads that failed. */
};

/**
 * Reader for one authority. It refers to the archive or session, thus keep that object open until
 * preview_readers() returns.
 */
class EstateReader {
public:
    /** Uses an open archive. */
    EstateReader(std::string authority, const Archive &archive)
        : authority_(std::move(authority)), archive_(&archive) {}
    EstateReader(std::string, const Archive &&) = delete;

    /** Uses an open REST or tmsh session. */
    EstateReader(std::string authority, const ReadSession &session)
        : authority_(std::move(authority)), session_(&session) {}
    EstateReader(std::string, const ReadSession &&) = delete;

private:
    friend ReaderPreview preview_readers(std::string_view, const std::vector<EstateReader> &);
    std::string authority_;
    const Archive *archive_{};
    const ReadSession *session_{};

    bigip_estate_reader native() const {
        const auto *name = reinterpret_cast<const std::uint8_t *>(authority_.data());
        return {{name, authority_.size()}, session_ ? session_->session_.get() : nullptr,
                archive_ ? archive_->archive_.get() : nullptr};
    }
};

/**
 * @anchor estate_preview_readers_cpp
 * Compares an estate manifest in JSON with the readers of its authorities. See
 * @ref cpp_estate_readers_example.
 */
inline ReaderPreview preview_readers(std::string_view manifest, const std::vector<EstateReader> &readers) {
    std::vector<bigip_estate_reader> native;
    native.reserve(readers.size());
    for (const auto &reader : readers) native.push_back(reader.native());
    const auto *bytes = reinterpret_cast<const std::uint8_t *>(manifest.data());
    char *message = nullptr;
    const auto *result = bigip_estate_preview_readers({bytes, manifest.size()}, native.data(), native.size(), &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!result) throw std::runtime_error(error ? error.get() : "Cannot preview BIG-IP estate");
    const std::unique_ptr<const bigip_estate_preview, decltype(&bigip_fixture_preview_free)>
        preview(result, bigip_fixture_preview_free);
    ReaderPreview output{detail::read_preview(preview.get()), {}};
    std::size_t count{};
    if (!bigip_estate_preview_diagnostic_count(preview.get(), &count)) {
        throw std::logic_error("Invalid estate diagnostics");
    }
    output.diagnostics.reserve(count);
    const auto optional_text = [](bigip_bytes value) {
        return value.length ? std::optional(detail::release_text(value)) : std::nullopt;
    };
    for (std::size_t index = 0; index < count; ++index) {
        bigip_preview_diagnostic diagnostic{};
        if (!bigip_estate_preview_diagnostic_at(preview.get(), index, &diagnostic)) {
            throw std::logic_error("Invalid estate diagnostic");
        }
        output.diagnostics.push_back({detail::release_object(diagnostic.object),
            detail::release_text(diagnostic.message), optional_text(diagnostic.classification),
            optional_text(diagnostic.delivery)});
    }
    return output;
}

/**
 * @anchor fixture_preflight_cpp
 * Examines each change of a fixture and its inverse. It does not apply them.
 * See @ref cpp_estate_example for a full program.
 */
inline FixtureCheck fixture_preflight(std::string_view document) {
    auto check = detail::run_fixture(document, bigip_fixture_preflight, bigip_fixture_check_free);
    std::size_t count{};
    if (!bigip_fixture_blocker_count(check.get(), &count)) throw std::logic_error("Invalid preflight result");
    FixtureCheck result;
    result.blockers.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        bigip_fixture_blocker blocker{};
        if (!bigip_fixture_blocker_at(check.get(), index, &blocker)) throw std::logic_error("Invalid preflight blocker");
        auto object = blocker.has_object ? std::optional(detail::release_object(blocker.object)) : std::nullopt;
        result.blockers.push_back({std::move(object), detail::release_text(blocker.reason)});
    }
    return result;
}

/**
 * @anchor fixture_rehearse_cpp
 * Runs a deployment in memory, and its rollback after a failure. If the document is not valid, it
 * throws std::runtime_error. If the checks find a blocker, the outcome has the mode rolled_back,
 * a failure and no writes.
 * See @ref cpp_estate_example for a full program.
 */
inline FixtureOutcome fixture_rehearse(std::string_view document) {
    auto outcome = detail::run_fixture(document, bigip_fixture_rehearse, bigip_fixture_outcome_free);
    bigip_fixture_info info{};
    if (!bigip_fixture_outcome_info(outcome.get(), &info)) throw std::logic_error("Invalid fixture outcome");
    FixtureOutcome result{static_cast<FixtureMode>(info.mode), detail::release_text(info.failure), {}, {}, {}};
    result.writes.reserve(info.write_count);
    for (std::size_t index = 0; index < info.write_count; ++index) {
        bigip_fixture_receipt write{};
        if (!bigip_fixture_write_at(outcome.get(), index, &write)) throw std::logic_error("Invalid fixture receipt");
        result.writes.push_back({detail::release_object(write.object), write.restoring, write.applied});
    }
    result.pending.reserve(info.pending_count);
    for (std::size_t index = 0; index < info.pending_count; ++index) {
        bigip_plan_object object{};
        if (!bigip_fixture_pending_at(outcome.get(), index, &object)) throw std::logic_error("Invalid pending fixture object");
        result.pending.push_back(detail::release_object(object));
    }
    result.observations.reserve(info.observation_count);
    for (std::size_t index = 0; index < info.observation_count; ++index) {
        bigip_fixture_observation value{};
        if (!bigip_fixture_observation_at(outcome.get(), index, &value)) throw std::logic_error("Invalid fixture observation");
        result.observations.push_back({detail::release_object(value.object), static_cast<ObservationState>(value.state),
            detail::release_text(value.revision),
            value.has_owner ? std::optional(detail::release_text(value.owner)) : std::nullopt,
            value.restorable, detail::release_text(value.configuration_json)});
    }
    return result;
}

/** Secrets that the agents of an estate must supply. */
struct EstateSecrets {
    std::string application; /**< Application of the manifest. */
    std::map<std::string, std::vector<SecretToken>> authorities; /**< Secrets of each authority that uses one. */
};

/**
 * @anchor estate_secrets_cpp
 * Finds the secrets in an estate manifest in JSON. It does not connect to a device. Before a
 * deployment, call SecretAgent::check() for each of them.
 * @throws std::invalid_argument If the manifest is not valid.
 * See @ref cpp_secrets_example for a full program.
 */
inline EstateSecrets estate_secrets(std::string_view manifest) {
    char *message = nullptr;
    const std::unique_ptr<const bigip_estate_secrets, decltype(&bigip_estate_secrets_free)> secrets(
        bigip_estate_secrets_new({reinterpret_cast<const std::uint8_t *>(manifest.data()), manifest.size()}, &message),
        bigip_estate_secrets_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!secrets) throw std::invalid_argument(error ? error.get() : "Cannot read the BIG-IP manifest");
    EstateSecrets result{bigip_estate_secrets_application(secrets.get()), {}};
    bigip_estate_secret item{};
    const auto optional = [](const char *text) {
        return text ? std::optional<std::string>(text) : std::nullopt;
    };
    for (std::size_t i = 0; bigip_estate_secret_at(secrets.get(), i, &item); ++i) {
        result.authorities[item.authority].push_back(
            {item.token.secret, optional(item.token.source), optional(item.token.version)});
    }
    return result;
}

}
#endif
