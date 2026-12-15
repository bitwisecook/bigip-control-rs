// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_ESTATE_HPP
#define TCL_LSP_BIGIP_ESTATE_HPP

#include "application.hpp"

namespace bigip {

/** Proposed action from comparing desired and observed configuration. */
enum class PreviewAction : std::uint32_t {
    create = BIGIP_PREVIEW_CREATE, update = BIGIP_PREVIEW_UPDATE,
    already_satisfied = BIGIP_PREVIEW_ALREADY_SATISFIED, blocked = BIGIP_PREVIEW_BLOCKED
};

/** Proposed estate step and the objects that must be ready first. */
struct FixturePreviewStep {
    PlanObject object; /**< Affected object. */
    PreviewAction action; /**< Proposed operation. */
    bool activation; /**< True when the object activates traffic. */
    std::vector<PlanObject> prerequisites; /**< Dependency identities. */
    std::string reason; /**< Explanation when the operation is blocked. */
};

/** A proposed change that cannot pass fixture preflight. */
struct FixtureBlocker {
    std::optional<PlanObject> object; /**< Affected object, when identified. */
    std::string reason; /**< Failed qualification. */
};

/** Result of checking forward changes and inverses. */
struct FixtureCheck {
    std::vector<FixtureBlocker> blockers; /**< Rejected qualifications. */

    /** Return true when every change and inverse is qualified. */
    bool ready() const { return blockers.empty(); }
};

/** Current transaction phase. */
enum class FixtureMode : std::uint32_t {
    apply = BIGIP_FIXTURE_APPLY, rollback = BIGIP_FIXTURE_ROLLBACK,
    complete = BIGIP_FIXTURE_COMPLETE, rolled_back = BIGIP_FIXTURE_ROLLED_BACK
};

/** Availability of an object in a fixture observation. */
enum class ObservationState : std::uint32_t {
    unknown = BIGIP_READ_UNKNOWN, present = BIGIP_READ_PRESENT,
    absent = BIGIP_READ_ABSENT, versioned_absent = BIGIP_READ_VERSIONED_ABSENT
};

/** One attempted forward or compensation write. */
struct FixtureReceipt {
    PlanObject object; /**< Target object. */
    bool restoring; /**< True for compensation. */
    bool applied; /**< True if the fixture accepted the change. */
};

/** Final configuration observation for an object. */
struct FixtureObservation {
    PlanObject object; /**< Observed object. */
    ObservationState state; /**< Configuration availability. */
    std::string revision; /**< Revision, when established. */
    std::optional<std::string> owner; /**< Owner, when recorded. */
    bool restorable; /**< True when the configuration can be restored. */
    std::string configuration_json; /**< Kind-specific configuration for a present object. */
};

/** Owned fixture outcome, with receipts and unresolved compensation. */
struct FixtureOutcome {
    FixtureMode mode; /**< Current transaction phase. */
    std::string failure; /**< Failure diagnostic, if any. */
    std::vector<FixtureReceipt> writes; /**< Attempted writes in execution order. */
    std::vector<PlanObject> pending; /**< Unresolved compensation operations. */
    std::vector<FixtureObservation> observations; /**< Final state in dependency order. */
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

}

/**
 * @anchor fixture_preview_cpp
 * Compare the manifest and observations in a fixture document.
 * See @ref cpp_estate_example for a complete program.
 */
inline std::vector<FixturePreviewStep> fixture_preview(std::string_view document) {
    auto preview = detail::run_fixture(document, bigip_fixture_preview, bigip_fixture_preview_free);
    std::size_t count{};
    if (!bigip_fixture_preview_count(preview.get(), &count)) throw std::logic_error("Invalid estate preview");
    std::vector<FixturePreviewStep> result;
    result.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        bigip_preview_step step{};
        if (!bigip_fixture_preview_at(preview.get(), index, &step)) throw std::logic_error("Invalid estate preview step");
        FixturePreviewStep value{detail::release_object(step.object), static_cast<PreviewAction>(step.action),
                                 step.activation, {}, detail::release_text(step.reason)};
        value.prerequisites.reserve(step.requires_count);
        for (std::size_t dependency = 0; dependency < step.requires_count; ++dependency) {
            bigip_plan_object object{};
            if (!bigip_fixture_preview_dependency_at(preview.get(), index, dependency, &object)) {
                throw std::logic_error("Invalid preview prerequisite");
            }
            value.prerequisites.push_back(detail::release_object(object));
        }
        result.push_back(std::move(value));
    }
    return result;
}

/**
 * @anchor fixture_preflight_cpp
 * Check an isolated fixture without applying its changes.
 * See @ref cpp_estate_example for a complete program.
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
 * Run an isolated fixture, including compensation on failure.
 * See @ref cpp_estate_example for a complete program.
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

}

#endif
