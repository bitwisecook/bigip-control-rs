// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_ESTATE_HPP
#define TCL_LSP_BIGIP_BINDING_ESTATE_HPP

#include "association.hpp"
#include "control.hpp"
#include "../../c/bigip/estate.h"

#include <array>
#include <chrono>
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

/** Policy used if a participant refuses after the estate has made its decision. */
enum class EstateFailurePolicy { revert, hold, retry };

/** A virtual server that serves traffic on one authority. */
struct EstateListener {
    std::string authority;
    std::string virtual_server;
};

/** A DNS pool and the listeners that serve it. */
struct EstateCohort {
    std::string pool;
    std::vector<EstateListener> listeners;
};

/** Two cohorts behind one Wide IP on a DNS authority. */
struct EstateServingPath {
    std::string name;
    std::string dns;
    std::string wide_ip;
    std::array<EstateCohort, 2> cohorts;
};

namespace detail {
template<class Function>
std::string estate_json(Function operation) {
    char *result = nullptr;
    control_call([&](bigip_error **error) { return operation(&result, error); });
    const Owned<char, bigip_text_free> owned(result);
    return std::string(owned.get());
}
}

/** An admitted stage that waits for the caller's durable decision. */
class PreparedEstate {
public:
    /** Returns the stage ID, which can be used after the handle closes. */
    std::string id() const { return bigip_prepared_estate_id(prepared_.get()); }

    /** Records the decision and switches the participants. Returns the outcomes as JSON. */
    std::string commit(const Call &call = Call::none()) {
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_prepared_estate_commit(prepared_.get(), call.native(), out, error);
        });
    }

    /** Aborts before the decision. Returns the status as JSON. */
    std::string stop(const Call &call = Call::none()) {
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_prepared_estate_stop(prepared_.get(), call.native(), out, error);
        });
    }

private:
    friend class EstateTransaction;
    explicit PreparedEstate(bigip_prepared_estate *prepared) noexcept : prepared_(prepared) {}
    detail::Owned<bigip_prepared_estate, bigip_prepared_estate_free> prepared_;
};

/** Drafts and qualifies a stage across its ordered participants. */
class EstateTransaction {
public:
    /** Returns the stage ID before or after preparation. */
    std::string id() const { return bigip_estate_transaction_id(tx_.get()); }

    /** Copies an unsubmitted device draft into its participant. No I/O. */
    void use_draft(const Transaction &draft) {
        detail::control_call([&](bigip_error **error) {
            return bigip_estate_transaction_use_draft(tx_.get(), draft.tx_.get(), error);
        });
    }

    /** Compiles a native YAML or JSON workload with a JSON role map. No I/O. */
    void use_workload(std::string_view document, std::string_view placement) {
        const auto text = detail::c_text(document);
        const auto roles = detail::c_text(placement);
        detail::control_call([&](bigip_error **error) {
            return bigip_estate_transaction_use_workload(tx_.get(), text.c_str(), roles.c_str(), error);
        });
    }

    /** Compiles a native workload with a management scope for checked recovery. No I/O. */
    void use_scoped_workload(std::string_view document, std::string_view placement,
                             std::string_view scope, bool accept_irreversible = false) {
        const auto text = detail::c_text(document);
        const auto roles = detail::c_text(placement);
        const auto management_scope = detail::c_text(scope);
        detail::control_call([&](bigip_error **error) {
            return bigip_estate_transaction_use_scoped_workload(tx_.get(), text.c_str(), roles.c_str(),
                                                                management_scope.c_str(),
                                                                accept_irreversible, error);
        });
    }

    /** Commits a scoped workload approved by its reviewed preview digest. */
    std::string commit_approved_workload(std::string_view approval, const Call &call = Call::none()) {
        const auto digest = detail::c_text(approval);
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_transaction_commit_approved_workload(tx_.get(), digest.c_str(),
                                                                    call.native(), out, error);
        });
    }

    /** Reads the matching scoped workload stage. Returns JSON null if it is absent. */
    std::string workload_status() {
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_transaction_workload_status(tx_.get(), out, error);
        });
    }

    /** Continues only the matching scoped workload stage. */
    std::string recover_workload(const Call &call = Call::none()) {
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_transaction_recover_workload(tx_.get(), call.native(), out, error);
        });
    }

    /** Reads the participants and returns the previews and traffic guarantee as JSON. */
    std::string preview(const Call &call = Call::none()) {
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_transaction_preview(tx_.get(), call.native(), out, error);
        });
    }

    /** Reads the live and idle cohorts as JSON. */
    std::string cohorts(const Call &call = Call::none()) const {
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_transaction_cohorts(tx_.get(), call.native(), out, error);
        });
    }

    /** Sets the grouped writer and its reviewed prior audit. No device write. */
    void sync_group(std::string_view writer, std::string_view prior_audit, bool accept_receiving_save,
                    std::optional<std::string_view> traffic_group = std::nullopt) {
        detail::NativeValues values;
        const auto *name = values.text(writer);
        const auto *audit = values.text(prior_audit);
        const auto *group = traffic_group ? values.text(*traffic_group) : nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_estate_transaction_sync_group(tx_.get(), name, audit, group,
                                                       accept_receiving_save, error);
        });
    }

    /** Reads the prior ConfigSync evidence as JSON. */
    std::string sync_preview(const Call &call = Call::none()) const {
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_transaction_sync_preview(tx_.get(), call.native(), out, error);
        });
    }

    /** Prepares all participants and stops before the durable decision. */
    PreparedEstate prepare(const Call &call = Call::none()) {
        bigip_prepared_estate *prepared = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_estate_transaction_prepare(tx_.get(), call.native(), &prepared, error);
        });
        return PreparedEstate(prepared);
    }

    /** Prepares and commits the stage. Returns participant outcomes as JSON. */
    std::string commit(const Call &call = Call::none()) {
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_transaction_commit(tx_.get(), call.native(), out, error);
        });
    }

private:
    friend class Estate;
    explicit EstateTransaction(bigip_estate_tx *transaction) noexcept : tx_(transaction) {}
    detail::Owned<bigip_estate_tx, bigip_estate_transaction_free> tx_;
};

/** What an estate load gives for one device: a view or a failure. */
struct EstateView {
    std::optional<View> view; /**< The view, or std::nullopt for a device that failed. */
    std::optional<error> failure; /**< The error of a device that failed. */
};

/** An estate shares the adaptor's drivers and journal. */
class Estate {
public:
    /** Opens the estate and copies the optional DNS serving paths. No I/O. */
    static Estate open(const Adaptor &adaptor, const std::vector<EstateServingPath> &paths = {}) {
        std::vector<std::array<std::vector<bigip_estate_listener>, 2>> listeners(paths.size());
        std::vector<bigip_estate_serving_path> native;
        detail::NativeValues values;
        for (std::size_t i = 0; i < paths.size(); ++i) {
            const auto &path = paths[i];
            bigip_estate_serving_path item{values.text(path.name), values.text(path.dns),
                                           values.text(path.wide_ip), {}};
            for (std::size_t cohort = 0; cohort < path.cohorts.size(); ++cohort) {
                const auto &source = path.cohorts[cohort];
                auto &target = listeners[i][cohort];
                for (const auto &listener : source.listeners) {
                    target.push_back({values.text(listener.authority), values.text(listener.virtual_server)});
                }
                item.cohorts[cohort] = {values.text(source.pool), target.data(), target.size()};
            }
            native.push_back(item);
        }
        bigip_estate *estate = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_estate_open(adaptor.adaptor_.get(), native.data(), native.size(), &estate, error);
        });
        return Estate(estate);
    }

    /** Reads the same objects from every device, by authority. Each device answers, and one that fails hides no other. */
    std::map<std::string, EstateView> load(const LoadOptions &options) const {
        return load_kept(options, std::chrono::milliseconds::zero());
    }
    /** As load(), and accepts answers of the caches by the rule of Device::load_kept(). */
    std::map<std::string, EstateView> load_kept(const LoadOptions &options, std::chrono::milliseconds max_age) const {
        const auto age = detail::age_ms(max_age);
        const detail::NativeLoad load(options);
        bigip_estate_views *found = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_estate_load_kept(estate_.get(), &load.native, age, &found, error);
        });
        const detail::Owned<bigip_estate_views, bigip_estate_views_free> owned(found);
        std::map<std::string, EstateView> views;
        for (std::size_t i = 0; i < bigip_estate_views_count(found); ++i) {
            auto &result = views[bigip_estate_views_authority_at(found, i)];
            if (auto *view = bigip_estate_views_take(found, i)) {
                result.view = detail::Handles::view(std::shared_ptr<const bigip_view>(view, bigip_view_free));
            } else {
                result.failure = error(detail::error_record(bigip_estate_views_error_at(found, i)));
            }
        }
        return views;
    }

    /** Resolves a workload or a native object in this estate without granting ownership.
     * Invokes the resolver synchronously and returns an owned report. A resolver exception is
     * nested in the typed SDK error.
     */
    AssociationReport workload_associations(const AssociationLookup &lookup,
                                             const AssociationResolver &resolver,
                                             const Call &call = Call::none()) const {
        detail::NativeValues values;
        const auto input = detail::association_lookup(values, lookup);
        detail::AssociationCallback context{resolver};
        const bigip_association_resolver callbacks{&context, detail::AssociationCallback::observe};
        bigip_association_report *report = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_estate_workload_associations(estate_.get(), &input, &callbacks,
                                                      call.native(), &report, error);
        });
        const detail::Owned<bigip_association_report, bigip_association_report_free> owned(report);
        return detail::association_report(owned.get());
    }

    /** Starts a draft for the named stage and its ordered authorities. No I/O. */
    EstateTransaction transaction(std::string_view release, std::string_view stage,
                                  const std::vector<std::string_view> &authorities,
                                  EstateFailurePolicy policy = EstateFailurePolicy::revert) const {
        const char *failure_policy = nullptr;
        switch (policy) {
        case EstateFailurePolicy::revert: failure_policy = "revert"; break;
        case EstateFailurePolicy::hold: failure_policy = "hold"; break;
        case EstateFailurePolicy::retry: failure_policy = "retry"; break;
        }
        if (!failure_policy) detail::throw_argument("Unknown estate failure policy");
        detail::NativeValues values;
        const auto *release_name = values.text(release);
        const auto *stage_name = values.text(stage);
        const auto *participants = values.texts(authorities);
        bigip_estate_tx *transaction = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_estate_transaction(estate_.get(), release_name, stage_name, participants,
                                            authorities.size(), failure_policy, &transaction, error);
        });
        return EstateTransaction(transaction);
    }

    /** Reads the prior evidence for a manual ConfigSync intent. */
    std::string config_sync_preview(std::string_view intent, const Call &call = Call::none()) const {
        const auto document = detail::c_text(intent);
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_config_sync_preview(estate_.get(), document.c_str(), call.native(), out, error);
        });
    }

    /** Applies or resumes a manual ConfigSync request. */
    std::string config_sync_apply(std::string_view request_id, std::string_view intent,
                                  bool accept_receiving_save, const Call &call = Call::none()) const {
        const auto request = detail::c_text(request_id);
        const auto document = detail::c_text(intent);
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_config_sync_apply(estate_.get(), request.c_str(), document.c_str(),
                                                 accept_receiving_save, call.native(), out, error);
        });
    }

    /** Reads the journalled ConfigSync request. Returns JSON null if it is absent. */
    std::string config_sync_status(std::string_view request_id, const Call &call = Call::none()) const {
        const auto request = detail::c_text(request_id);
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_config_sync_status(estate_.get(), request.c_str(), call.native(), out, error);
        });
    }

    /** Reads the journalled status as JSON. An unknown ID gives a not-found error. */
    std::string status(std::string_view id, const Call &call = Call::none()) const {
        const auto name = detail::c_text(id);
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_status(estate_.get(), name.c_str(), call.native(), out, error);
        });
    }

    /** Continues unfinished stages from the same journal. Returns statuses as a JSON array. */
    std::string recover(const Call &call = Call::none()) const {
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_recover(estate_.get(), call.native(), out, error);
        });
    }

    /** Ends a stage that recovery cannot finish, recording the operator and reason. */
    std::string close_stage(std::string_view id, std::string_view actor, std::string_view reason,
                            const Call &call = Call::none()) const {
        detail::NativeValues values;
        const auto *name = values.text(id);
        const auto *operator_name = values.text(actor);
        const auto *details = values.text(reason);
        return detail::estate_json([&](char **out, bigip_error **error) {
            return bigip_estate_close(estate_.get(), name, operator_name, details, call.native(), out, error);
        });
    }

private:
    explicit Estate(bigip_estate *estate) noexcept : estate_(estate) {}
    detail::Owned<bigip_estate, bigip_estate_free> estate_;
};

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
struct EstatePreview {
    std::vector<FixturePreviewStep> steps; /**< Steps, in dependency order. */
    std::vector<ReadDiagnostic> diagnostics; /**< Reads that failed. */
};

inline EstatePreview Drivers::preview(std::string_view manifest, const RequestOptions &options) const {
    const bigip_bytes document{reinterpret_cast<const std::uint8_t *>(manifest.data()), manifest.size()};
    const auto preview = detail::Raw::get<bigip_estate_preview, bigip_fixture_preview_free>(
        options, [&](auto *providers, auto *call, auto **result, auto **error) {
            return bigip_drivers_preview(drivers_.get(), providers, document, call, result, error);
        });
    EstatePreview output{detail::read_preview(preview.get()), {}};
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
