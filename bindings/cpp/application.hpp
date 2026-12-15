// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_APPLICATION_HPP
#define TCL_LSP_BIGIP_APPLICATION_HPP

#include "archive.hpp"

namespace bigip {

/** An estate reference independent of a device connection. */
struct PlanObject {
    std::string authority; /**< Configuration authority. */
    std::string partition; /**< Partition reported by the authority. */
    ObjectKind kind; /**< Managed object kind. */
    std::string name; /**< Original object name, qualified when available. */
};

/** An object and its traffic weight within an allocation. */
struct WeightedTarget {
    PlanObject object; /**< Object identity. */
    std::uint16_t basis_points; /**< Traffic share. 10,000 is 100 percent. */
};

/** The traffic allocations on each side of a planned stage. */
struct TrafficAllocation {
    std::string site; /**< Site identifier. */
    PlanObject ingress; /**< Listener whose allocation changes. */
    std::vector<WeightedTarget> before; /**< Weights before the stage. */
    std::vector<WeightedTarget> after; /**< Weights proposed by this stage. */
};

/** A planned change with its prerequisite objects. */
struct EstateStep {
    PlanObject object; /**< Object identity. */
    bool activation; /**< True when the change activates traffic. */
    std::vector<PlanObject> prerequisites; /**< Objects that must be ready first. */
};

/** A release phase with dependency-ordered estate steps and changed scopes. */
struct ReleaseStage {
    std::size_t number; /**< One-based stage number. */
    bool promotion; /**< True when the stage completes promotion. */
    std::string estate_revision; /**< Estate revision for this stage. */
    std::vector<TrafficAllocation> allocations; /**< Changed scopes in site order. */
    std::vector<EstateStep> steps; /**< Changes in dependency order. */
};

/** Ordered stages of an offline release. Owns its strings and collections. */
struct ReleasePlan {
    std::string application; /**< Application name. */
    std::string blue_revision; /**< Original revision. */
    std::string green_revision; /**< Candidate revision. */
    std::vector<ReleaseStage> stages; /**< Stages in execution order. */
};

namespace detail {

inline std::string release_text(bigip_bytes bytes) {
    return bytes.length ? std::string(reinterpret_cast<const char *>(bytes.data), bytes.length) : std::string{};
}

inline PlanObject release_object(const bigip_plan_object &object) {
    return {release_text(object.authority), release_text(object.partition), static_cast<ObjectKind>(object.kind),
            release_text(object.name)};
}

inline void check_plan_view(bool success) {
    if (!success) throw std::logic_error("incomplete native release plan");
}

inline std::vector<WeightedTarget> release_targets(const bigip_release_plan *plan, std::size_t stage,
                                                    std::size_t allocation, bool after, std::size_t count) {
    std::vector<WeightedTarget> result;
    result.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        bigip_release_target target{};
        check_plan_view(bigip_release_target_at(plan, stage, allocation, after, index, &target));
        result.push_back({release_object(target.object), target.basis_points});
    }
    return result;
}

inline ReleaseStage release_stage(const bigip_release_plan *plan, std::size_t index) {
    bigip_release_stage stage{};
    check_plan_view(bigip_release_stage_at(plan, index, &stage));
    ReleaseStage result{stage.number, stage.promotion, release_text(stage.estate_revision), {}, {}};
    result.allocations.reserve(stage.allocation_count);
    for (std::size_t offset = 0; offset < stage.allocation_count; ++offset) {
        bigip_release_allocation allocation{};
        check_plan_view(bigip_release_allocation_at(plan, index, offset, &allocation));
        result.allocations.push_back({release_text(allocation.site), release_object(allocation.ingress),
            release_targets(plan, index, offset, false, allocation.before_count),
            release_targets(plan, index, offset, true, allocation.after_count)});
    }
    result.steps.reserve(stage.step_count);
    for (std::size_t offset = 0; offset < stage.step_count; ++offset) {
        bigip_release_step step{};
        check_plan_view(bigip_release_step_at(plan, index, offset, &step));
        EstateStep view{release_object(step.object), step.activation, {}};
        view.prerequisites.reserve(step.requires_count);
        for (std::size_t dependency = 0; dependency < step.requires_count; ++dependency) {
            bigip_plan_object object{};
            check_plan_view(bigip_release_dependency_at(plan, index, offset, dependency, &object));
            view.prerequisites.push_back(release_object(object));
        }
        result.steps.push_back(std::move(view));
    }
    return result;
}

}

/**
 * @anchor plan_release_cpp
 * Plan an offline canary or blue/green release from UTF-8. Invalid releases raise std::runtime_error.
 * See @ref cpp_rollout_example for a complete program.
 */
inline ReleasePlan plan_release(std::string_view document) {
    const auto *bytes = reinterpret_cast<const std::uint8_t *>(document.data());
    char *message = nullptr;
    const auto *native = bigip_plan_release({bytes, document.size()}, &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!native) throw std::runtime_error(error ? error.get() : "Cannot plan BIG-IP release");
    const std::unique_ptr<const bigip_release_plan, decltype(&bigip_release_plan_free)> plan(native, bigip_release_plan_free);
    bigip_release_info info{};
    detail::check_plan_view(bigip_release_plan_info(plan.get(), &info));
    ReleasePlan result{detail::release_text(info.application), detail::release_text(info.blue_revision),
                       detail::release_text(info.green_revision), {}};
    result.stages.reserve(info.stage_count);
    for (std::size_t index = 0; index < info.stage_count; ++index) {
        result.stages.push_back(detail::release_stage(plan.get(), index));
    }
    return result;
}

}

#endif
