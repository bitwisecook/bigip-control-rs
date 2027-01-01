// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_BINDING_REPORT_HPP
#define BIGIP_BINDING_REPORT_HPP

#include "control.hpp"
#include "../../c/bigip/report.h"

#include <chrono>
#include <cstddef>
#include <cstdint>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

/**
 * @file
 * The reports of a device, ConfigSync and the stages of an estate. Each report owns its data, so it
 * stays valid after the device closes. `parse()` of a report reads the JSON that a program stored.
 */

namespace bigip {

namespace detail {
inline std::string report_text(const char *text) { return text ? std::string(text) : std::string(); }

inline std::optional<std::string> report_maybe(const char *text) {
    return text ? std::optional<std::string>(text) : std::nullopt;
}

inline std::vector<std::string> report_texts(const char *const *texts, std::size_t count) {
    return std::vector<std::string>(texts, texts + count);
}

/** Each item of an array of a report, as its C++ type. */
template<class Item, class Make>
auto report_items(const Item *items, std::size_t count, Make make) {
    std::vector<decltype(make(*items))> made;
    made.reserve(count);
    for (std::size_t i = 0; i < count; ++i) made.push_back(make(items[i]));
    return made;
}

/** Reads the JSON of a report with its parser. */
template<auto Parse, auto Free, class Report, class Make>
auto report_parse(std::string_view json, Make make) {
    const auto text = c_text(json);
    Report *report = nullptr;
    control_call([&](bigip_error **error) { return Parse(text.c_str(), &report, error); });
    const Owned<Report, Free> owned(report);
    return make(report);
}

/** The JSON of a call. */
template<class Function>
std::string report_json(Function operation) {
    char *result = nullptr;
    control_call([&](bigip_error **error) { return operation(&result, error); });
    const Owned<char, bigip_text_free> owned(result);
    return std::string(owned.get());
}
}

// ---------------------------------------------------------------------------------------------
// ConfigSync

/** The identifier of one commit in a device group. */
struct ConfigSyncRevision {
    std::string originator; /**< Full name of the device that made the change. */
    std::uint64_t id = 0; /**< Number of the commit. */
    std::uint64_t device_data_id = 0; /**< Number of the data of the device. */
    std::uint64_t timestamp = 0; /**< Native time stamp. It has no meaning outside the device group. */

    friend bool operator==(const ConfigSyncRevision &a, const ConfigSyncRevision &b) {
        return a.originator == b.originator && a.id == b.id && a.device_data_id == b.device_data_id &&
               a.timestamp == b.timestamp;
    }
    friend bool operator!=(const ConfigSyncRevision &a, const ConfigSyncRevision &b) { return !(a == b); }
};

/** A device group, as one of its devices sees it. */
struct ConfigSyncGroup {
    std::string group; /**< Full path of the group. */
    std::string local; /**< Full name of the device that gave the answer. */
    std::optional<bool> auto_sync; /**< The group synchronises without a command. Empty if not known. */
    std::optional<bool> full_load_on_sync; /**< Each push loads the full configuration. Empty if not known. */
    std::optional<std::string> kind; /**< `sync-only` or `sync-failover`. Empty if not known. */
    /** The commit of each device by its full name. Empty if the commit is not known. */
    std::map<std::string, std::optional<ConfigSyncRevision>> members;

    /** Reads the JSON of Device::config_sync_group_json(). */
    static ConfigSyncGroup parse(std::string_view json);
};

/** A device group with all its peers, and the commit that each of them must have. */
struct ConfigSyncTarget {
    std::string group; /**< Full path of the group. */
    std::map<std::string, std::string> peers; /**< Full name of the device behind each authority. */
    ConfigSyncRevision expected; /**< The commit. */

    /** Gives the JSON of the target. */
    std::string json() const;
};

/** A push of the commit of one device to its full group. */
struct ConfigSyncIntent {
    std::string writer; /**< Authority of the device that has the new commit. */
    ConfigSyncRevision previous; /**< The commit that all the peers had before the change. */
    ConfigSyncTarget target; /**< The group, and the new commit. */

    /** Gives the JSON of the push. */
    std::string json() const;
};

/** What each peer reports. */
struct ConfigSyncEvidence {
    ConfigSyncRevision expected; /**< The commit that each peer must have. */
    std::map<std::string, ConfigSyncGroup> peers; /**< The answer of each authority. */
    bool converged = false; /**< True if each peer has the expected commit. */
};

/** Whether a push can start, and why not. */
struct ConfigSyncPreview {
    ConfigSyncIntent intent; /**< The push. */
    ConfigSyncEvidence evidence; /**< What each peer reports now. */
    /** The reason for each authority that stops the push: `membership`, `group-policy` or `revision`. */
    std::map<std::string, std::string> blocked;
    bool receiving_peers_can_save = false; /**< A peer that receives the configuration can also save it. */
    bool ready = false; /**< True if the push can start. */

    /** Reads the JSON of Estate::config_sync_preview_json(). */
    static ConfigSyncPreview parse(std::string_view json);
};

/** One push in the journal. */
struct ConfigSyncRecord {
    std::string id; /**< Identifier of the push. */
    ConfigSyncIntent intent; /**< The push. */
    std::string state; /**< `attempted` or `acknowledged` without a result, `not-sent` or `satisfied`. */
    bool acknowledged = false; /**< The device took the command. It does not tell that the peers have the commit. */
    std::optional<ConfigSyncEvidence> evidence; /**< What the peers reported at the end. */

    /** Reads the JSON of a push. It is empty for JSON null, when the journal does not have the request. */
    static std::optional<ConfigSyncRecord> parse(std::string_view json);
};

namespace detail {
inline ConfigSyncRevision sync_revision(const bigip_config_sync_revision &revision) {
    return {report_text(revision.originator), revision.id, revision.device_data_id, revision.timestamp};
}

inline ConfigSyncGroup sync_group(const bigip_config_sync_group &group) {
    ConfigSyncGroup made{report_text(group.group), report_text(group.local), std::nullopt, std::nullopt,
                         report_maybe(group.kind), {}};
    if (group.has_auto_sync) made.auto_sync = group.auto_sync;
    if (group.has_full_load_on_sync) made.full_load_on_sync = group.full_load_on_sync;
    for (std::size_t i = 0; i < group.member_count; ++i) {
        const auto &member = group.members[i];
        auto &revision = made.members[member.name];
        if (member.revision) revision = sync_revision(*member.revision);
    }
    return made;
}

inline ConfigSyncTarget sync_target(const bigip_config_sync_target &target) {
    ConfigSyncTarget made{report_text(target.group), {}, sync_revision(target.expected)};
    for (std::size_t i = 0; i < target.peer_count; ++i) {
        made.peers.emplace(target.peers[i].authority, target.peers[i].device);
    }
    return made;
}

inline ConfigSyncIntent sync_intent(const bigip_config_sync_intent &intent) {
    return {report_text(intent.writer), sync_revision(intent.previous), sync_target(intent.target)};
}

inline ConfigSyncEvidence sync_evidence(const bigip_config_sync_evidence &evidence) {
    ConfigSyncEvidence made{sync_revision(evidence.expected), {}, evidence.converged};
    for (std::size_t i = 0; i < evidence.answer_count; ++i) {
        made.peers.emplace(evidence.answers[i].authority, sync_group(evidence.answers[i].status));
    }
    return made;
}

inline std::map<std::string, ConfigSyncEvidence> sync_writers(const bigip_config_sync_writer *writers,
                                                              std::size_t count) {
    std::map<std::string, ConfigSyncEvidence> made;
    for (std::size_t i = 0; i < count; ++i) made.emplace(writers[i].writer, sync_evidence(writers[i].evidence));
    return made;
}

/** Keeps the C form of a target or an intent while C reads it. */
class NativeSync {
public:
    bigip_config_sync_revision add(const ConfigSyncRevision &revision) {
        return {values_.text(revision.originator), revision.id, revision.device_data_id, revision.timestamp};
    }
    bigip_config_sync_target add(const ConfigSyncTarget &target) {
        for (const auto &[authority, device] : target.peers) {
            peers_.push_back({values_.text(authority), values_.text(device)});
        }
        return {values_.text(target.group), peers_.data(), peers_.size(), add(target.expected)};
    }
    bigip_config_sync_intent add(const ConfigSyncIntent &intent) {
        return {values_.text(intent.writer), add(intent.previous), add(intent.target)};
    }

private:
    NativeValues values_;
    std::vector<bigip_config_sync_peer> peers_;
};
}

inline ConfigSyncGroup ConfigSyncGroup::parse(std::string_view json) {
    return detail::report_parse<bigip_config_sync_group_parse, bigip_config_sync_group_free, bigip_config_sync_group>(
        json, [](const auto *group) { return detail::sync_group(*group); });
}

inline std::string ConfigSyncTarget::json() const {
    detail::NativeSync native;
    const auto target = native.add(*this);
    return detail::report_json([&](char **out, bigip_error **error) {
        return bigip_config_sync_target_json(&target, out, error);
    });
}

inline std::string ConfigSyncIntent::json() const {
    detail::NativeSync native;
    const auto intent = native.add(*this);
    return detail::report_json([&](char **out, bigip_error **error) {
        return bigip_config_sync_intent_json(&intent, out, error);
    });
}

inline ConfigSyncPreview ConfigSyncPreview::parse(std::string_view json) {
    return detail::report_parse<bigip_config_sync_preview_parse, bigip_config_sync_preview_free,
                                bigip_config_sync_preview>(json, [](const auto *preview) {
        ConfigSyncPreview made{detail::sync_intent(preview->intent), detail::sync_evidence(preview->evidence), {},
                               preview->receiving_peers_can_save, preview->ready};
        for (std::size_t i = 0; i < preview->blocked_count; ++i) {
            made.blocked.emplace(preview->blocked[i].authority, preview->blocked[i].reason);
        }
        return made;
    });
}

inline std::optional<ConfigSyncRecord> ConfigSyncRecord::parse(std::string_view json) {
    return detail::report_parse<bigip_config_sync_record_parse, bigip_config_sync_record_free,
                                bigip_config_sync_record>(json, [](const auto *record) {
        if (!record) return std::optional<ConfigSyncRecord>();
        ConfigSyncRecord made{detail::report_text(record->id), detail::sync_intent(record->intent),
                              detail::report_text(record->state), record->acknowledged, std::nullopt};
        if (record->evidence) made.evidence = detail::sync_evidence(*record->evidence);
        return std::optional(std::move(made));
    });
}

// ---------------------------------------------------------------------------------------------
// Stages of an estate

/** One device of a stage. */
struct StageParticipant {
    std::string name; /**< Authority. */
    std::string phase; /**< `preparing`, `prepared`, `aborted`, `switched`, `refused`, `in-doubt` or `reverted`. */
};

/** The first failure of a stage. */
struct StageFailure {
    std::string name; /**< Authority of the device. */
    std::string code; /**< Stable code of the error. */
    std::string message; /**< Error, as text for people. */
};

/** A device group that a stage keeps for itself. */
struct StageReservation {
    ConfigSyncTarget before; /**< The group, with the commit of its peers before the stage. */
    std::optional<std::string> traffic_group; /**< The traffic group. Empty for a group that only synchronises. */
    std::optional<ConfigSyncRevision> expected; /**< The commit of the stage. Empty before it exists. */
    std::optional<ConfigSyncEvidence> evidence; /**< What each peer reported. Empty before that. */
    std::optional<std::string> serving; /**< The authority that had the traffic at the last check. */
};

/** The decision of a person to end a stage that no recovery can finish. */
struct StageClosure {
    std::string actor; /**< Who decided. */
    std::string reason; /**< Why. */
    std::chrono::system_clock::time_point at; /**< When. */
};

/** What the journal knows about a stage. */
struct StageStatus {
    std::string id; /**< Identifier of the stage. */
    std::string state; /**< `preparing`, `prepared`, `decided`, `committed`, `aborted` or `partial`. */
    std::uint64_t epoch = 0; /**< It increases when another coordinator continues the stage. */
    bool decided = false; /**< True after the decision to switch. */
    std::vector<StageParticipant> participants; /**< The devices, in the order of the switches. */
    std::optional<StageFailure> first_failure; /**< The first failure. */
    std::optional<std::string> workload_approval; /**< Digest of the approved workload. */
    std::map<std::string, StageReservation> config_sync; /**< The device group of each writer. */
    std::optional<StageClosure> closed; /**< The decision to end the stage. */

    /** Reads the JSON of one status or of a list. It is empty for JSON null. */
    static std::vector<StageStatus> parse(std::string_view json);
};

/** One field before the change, after the change, and in the readback. The values are texts. */
struct AuditedField {
    std::string path; /**< Path of the field. */
    std::string baseline; /**< Value before the change. */
    std::string after; /**< Value of the plan. */
    std::string current; /**< Value in the readback. */
    std::string standing; /**< `after`, `baseline`, `other`, `another-form` or `not-proven`. */
};

/** The readback of a commit, with its verdict. */
struct CommitAudit {
    Key key; /**< The object that the change goes through. */
    std::string attempt; /**< Identifier of the attempt. */
    /** `committed`, `incomplete`, `drifted`, `integrity`, `not-committed`, `satisfied`, `readback-only`
     *  or `in-doubt`. */
    std::string verdict;
    std::string source; /**< Driver of the read. */
    std::optional<std::uint64_t> revision; /**< Revision of the object. */
    std::optional<std::uint64_t> fence_generation; /**< Revision of the fence, where the route has one. */
    std::vector<AuditedField> fields; /**< Each field. */

    /** Reads the JSON of bigip_outcome_audit(). */
    static CommitAudit parse(std::string_view json);
};

/** The result of one device of a stage. */
struct StageOutcome {
    std::string name; /**< Authority. */
    std::string run; /**< Identifier of its run. */
    bool committed = false; /**< True if the change is on the device. */
    std::optional<std::string> attempt; /**< Identifier of the attempt. */
    std::optional<CommitAudit> audit; /**< The readback. */

    /** Reads the JSON of a commit. */
    static std::vector<StageOutcome> parse(std::string_view json);
};

/** The preview of one device of a stage. */
struct StageParticipantPreview {
    std::string name; /**< Authority. */
    Preview preview; /**< Its preview. */
};

/** The preview of a stage. */
struct StagePreview {
    std::string guarantee; /**< `mixed-versions` or `atomic-for-traffic`. */
    /** The authorities in the order of the switches for `mixed-versions`, and the serving paths for
     *  `atomic-for-traffic`. */
    std::vector<std::string> names;
    std::vector<StageParticipantPreview> participants; /**< The preview of each device. */
    std::optional<std::string> approval; /**< Digest for EstateTransaction::commit_approved_workload(). */
    std::map<std::string, ConfigSyncEvidence> config_sync; /**< What the peers of each writer report. */
};

namespace detail {
inline CommitAudit report_audit(const bigip_commit_audit &read) {
    CommitAudit made{Handles::copy_key(read.key), report_text(read.attempt), report_text(read.verdict),
                     report_text(read.source), std::nullopt, std::nullopt, {}};
    if (read.has_revision) made.revision = read.revision;
    if (read.has_fence_generation) made.fence_generation = read.fence_generation;
    made.fields = report_items(read.fields, read.field_count, [](const auto &field) {
        return AuditedField{report_text(field.path), report_text(field.baseline), report_text(field.after),
                            report_text(field.current), report_text(field.standing)};
    });
    return made;
}
}

inline std::vector<StageStatus> StageStatus::parse(std::string_view json) {
    const auto reservation = [](const bigip_stage_reservation &kept) {
        StageReservation made{detail::sync_target(kept.before), detail::report_maybe(kept.traffic_group), std::nullopt,
                              std::nullopt, detail::report_maybe(kept.serving)};
        if (kept.expected) made.expected = detail::sync_revision(*kept.expected);
        if (kept.evidence) made.evidence = detail::sync_evidence(*kept.evidence);
        return made;
    };
    const auto status = [&](const bigip_stage &stage) {
        StageStatus made;
        made.id = detail::report_text(stage.id);
        made.state = detail::report_text(stage.state);
        made.epoch = stage.epoch;
        made.decided = stage.decided;
        made.participants = detail::report_items(stage.participants, stage.participant_count, [](const auto &one) {
            return StageParticipant{detail::report_text(one.name), detail::report_text(one.phase)};
        });
        if (const auto *failure = stage.first_failure) {
            made.first_failure = StageFailure{detail::report_text(failure->name), detail::report_text(failure->code),
                                              detail::report_text(failure->message)};
        }
        made.workload_approval = detail::report_maybe(stage.workload_approval);
        for (std::size_t i = 0; i < stage.reservation_count; ++i) {
            made.config_sync.emplace(stage.reservations[i].writer, reservation(stage.reservations[i]));
        }
        if (const auto *closed = stage.closed) {
            made.closed = StageClosure{detail::report_text(closed->actor), detail::report_text(closed->reason),
                                       std::chrono::system_clock::time_point(std::chrono::seconds(closed->at))};
        }
        return made;
    };
    return detail::report_parse<bigip_stages_parse, bigip_stages_free, bigip_stages>(
        json, [&](const auto *found) { return detail::report_items(found->stages, found->stage_count, status); });
}

inline std::vector<StageOutcome> StageOutcome::parse(std::string_view json) {
    const auto outcome = [](const bigip_stage_outcome &one) {
        StageOutcome made{detail::report_text(one.name), detail::report_text(one.run), one.committed,
                          detail::report_maybe(one.attempt), std::nullopt};
        if (one.audit) made.audit = detail::report_audit(*one.audit);
        return made;
    };
    return detail::report_parse<bigip_stage_outcomes_parse, bigip_stage_outcomes_free, bigip_stage_outcomes>(
        json, [&](const auto *all) { return detail::report_items(all->outcomes, all->outcome_count, outcome); });
}

// ---------------------------------------------------------------------------------------------
// State of a device

/** The answer of a device to its first password. */
struct FirstContact {
    std::string state; /**< `active`, `expired` or `unconfirmed`. */
    std::uint16_t http_status = 0; /**< HTTP status of the answer. */
};

/** What a device says about its own start. A flag is empty if the device did not give it. */
struct BaselineReadiness {
    std::optional<std::string> mcp_phase; /**< Phase of the configuration service. */
    std::optional<bool> config; /**< The device can take changes of its configuration. */
    std::optional<bool> license; /**< The device can take licence commands. It is also true without a licence. */
    std::optional<bool> provision; /**< The device can take changes of its modules. */
    bool configuration_ready = false; /**< True if the device can take a change now. */
};

/** The licence of a device. A member is empty if the device did not give it. */
struct LicenseStatus {
    std::optional<std::string> licensed_version; /**< Version of the licence. */
    std::optional<std::string> platform_id; /**< Platform. */
    std::optional<std::string> license_end_date; /**< Last day of the licence, as the device writes it. */
    std::optional<std::string> service_check_date; /**< Day of the service check, as the device writes it. */
};

/** The management DNS lists. In a change, an empty optional leaves the list of the device as it is. */
struct DnsSettings {
    std::optional<std::vector<std::string>> name_servers; /**< Addresses of the DNS servers, in order. */
    std::optional<std::vector<std::string>> search; /**< Search domains, in order. */
};

/** The management NTP list. */
struct NtpSettings {
    std::optional<std::vector<std::string>> servers; /**< Addresses or names of the NTP servers, in order. */
};

/** A product with its version and its build. */
struct SoftwareRelease {
    std::string product; /**< Product, such as `BIG-IP`. */
    std::string version; /**< Version. */
    std::string build; /**< Build. */

    friend bool operator==(const SoftwareRelease &a, const SoftwareRelease &b) {
        return a.product == b.product && a.version == b.version && a.build == b.build;
    }
    friend bool operator!=(const SoftwareRelease &a, const SoftwareRelease &b) { return !(a == b); }
};

/** A software image on a device. */
struct SoftwareImage {
    std::string name; /**< Name of the ISO file. */
    std::optional<SoftwareRelease> release; /**< Its release. */
    std::optional<bool> verified; /**< The device checked the image, and it is good. */
};

/** A boot volume. */
struct SoftwareVolume {
    std::string name; /**< Name, such as `HD1.2`. */
    std::optional<bool> active; /**< The device runs from this volume. */
    std::optional<SoftwareRelease> release; /**< Its release. */
    bool empty = false; /**< The device says that the volume has no software. */
    std::optional<std::string> status; /**< State of the last installation, such as `complete`. */
};

/** The software images and the boot volumes of a device. */
struct SoftwareInventory {
    std::vector<SoftwareImage> images; /**< The images. */
    std::vector<SoftwareVolume> volumes; /**< The volumes. */
};

/** An object that the change of a run in doubt can have made. */
struct RunObject {
    Key key; /**< The object. */
    std::optional<std::uint64_t> generation; /**< Its generation, if the device gave one. */
};

/** What a device shows for a run in doubt. */
struct RunEvidence {
    std::string run; /**< Identifier of the run. */
    Key target; /**< The object that the run changes. */
    /** The objects that the change can have made. Another program can have made them too. */
    std::vector<RunObject> present;
    std::chrono::system_clock::time_point close_after; /**< When Run::close() can end the run. */
    std::string digest; /**< Digest for Run::close(). */

    /** Reads the JSON of bigip_run_review(). */
    static RunEvidence parse(std::string_view json);
};

namespace detail {
inline std::optional<bool> report_flag(bool given, bool value) {
    return given ? std::optional<bool>(value) : std::nullopt;
}

inline std::optional<std::vector<std::string>> report_list(bool given, const char *const *texts, std::size_t count) {
    return given ? std::optional(report_texts(texts, count)) : std::nullopt;
}

inline std::optional<SoftwareRelease> report_release(const bigip_software_release *release) {
    if (!release) return std::nullopt;
    return SoftwareRelease{report_text(release->product), report_text(release->version), report_text(release->build)};
}

inline std::string network_json(const bigip_network_settings &settings) {
    return report_json([&](char **out, bigip_error **error) {
        return bigip_network_settings_json(&settings, out, error);
    });
}
}

inline CommitAudit CommitAudit::parse(std::string_view json) {
    return detail::report_parse<bigip_commit_audit_parse, bigip_commit_audit_free, bigip_commit_audit>(
        json, [](const auto *read) { return detail::report_audit(*read); });
}

inline RunEvidence RunEvidence::parse(std::string_view json) {
    return detail::report_parse<bigip_run_evidence_parse, bigip_run_evidence_free, bigip_run_evidence>(
        json, [](const auto *read) {
            return RunEvidence{
                detail::report_text(read->run), detail::Handles::copy_key(read->target),
                detail::report_items(read->present, read->present_count, [](const auto &one) {
                    return RunObject{detail::Handles::copy_key(one.key),
                                     one.has_generation ? std::optional(one.generation) : std::nullopt};
                }),
                std::chrono::system_clock::time_point(std::chrono::seconds(read->close_after)),
                detail::report_text(read->digest)};
        });
}

inline RunEvidence Run::review(const Call &call) const {
    return RunEvidence::parse(detail::report_json(
        [&](char **out, bigip_error **error) { return bigip_run_review(run_.get(), call.native(), out, error); }));
}

inline std::optional<CommitAudit> Outcome::audit() const {
    const auto *json = bigip_outcome_audit(outcome_.get());
    return json ? std::optional(CommitAudit::parse(json)) : std::nullopt;
}

inline FirstContact Device::first_contact(const SecretToken &current, const Call &call) const {
    const detail::NativeSecretToken token(current);
    const auto json = read_json([&](char **out, bigip_error **error) {
        return bigip_device_first_contact(device_.get(), token.get(), call.native(), out, error);
    });
    return detail::report_parse<bigip_first_contact_parse, bigip_first_contact_free, bigip_first_contact>(
        json, [](const auto *read) { return FirstContact{detail::report_text(read->state), read->http_status}; });
}

inline BaselineReadiness Device::baseline_readiness(const Call &call) const {
    const auto json = read_json([&](char **out, bigip_error **error) {
        return bigip_device_baseline_readiness(device_.get(), call.native(), out, error);
    });
    return detail::report_parse<bigip_baseline_readiness_parse, bigip_baseline_readiness_free,
                                bigip_baseline_readiness>(json, [](const auto *read) {
        return BaselineReadiness{detail::report_maybe(read->mcp_phase),
                                 detail::report_flag(read->has_config, read->config),
                                 detail::report_flag(read->has_license, read->license),
                                 detail::report_flag(read->has_provision, read->provision), read->configuration_ready};
    });
}

inline LicenseStatus Device::license_status(const Call &call) const {
    const auto json = read_json([&](char **out, bigip_error **error) {
        return bigip_device_license_status(device_.get(), call.native(), out, error);
    });
    return detail::report_parse<bigip_license_status_parse, bigip_license_status_free, bigip_license_status>(
        json, [](const auto *read) {
            return LicenseStatus{detail::report_maybe(read->licensed_version), detail::report_maybe(read->platform_id),
                                 detail::report_maybe(read->license_end_date),
                                 detail::report_maybe(read->service_check_date)};
        });
}

inline DnsSettings Device::dns_settings(const Call &call) const {
    const auto json = read_json([&](char **out, bigip_error **error) {
        return bigip_device_network_settings(device_.get(), "dns", call.native(), out, error);
    });
    return detail::report_parse<bigip_network_settings_parse, bigip_network_settings_free, bigip_network_settings>(
        json, [](const auto *read) {
            return DnsSettings{detail::report_list(read->has_name_servers, read->name_servers, read->name_server_count),
                               detail::report_list(read->has_search, read->search, read->search_count)};
        });
}

inline NtpSettings Device::ntp_settings(const Call &call) const {
    const auto json = read_json([&](char **out, bigip_error **error) {
        return bigip_device_network_settings(device_.get(), "ntp", call.native(), out, error);
    });
    return detail::report_parse<bigip_network_settings_parse, bigip_network_settings_free, bigip_network_settings>(
        json, [](const auto *read) {
            return NtpSettings{detail::report_list(read->has_servers, read->servers, read->server_count)};
        });
}

inline SoftwareInventory Device::software_inventory(const Call &call) const {
    const auto json = read_json([&](char **out, bigip_error **error) {
        return bigip_device_software_inventory(device_.get(), call.native(), out, error);
    });
    return detail::report_parse<bigip_software_inventory_parse, bigip_software_inventory_free,
                                bigip_software_inventory>(json, [](const auto *read) {
        return SoftwareInventory{
            detail::report_items(read->images, read->image_count, [](const auto &image) {
                return SoftwareImage{detail::report_text(image.name), detail::report_release(image.release),
                                     detail::report_flag(image.has_verified, image.verified)};
            }),
            detail::report_items(read->volumes, read->volume_count, [](const auto &volume) {
                return SoftwareVolume{detail::report_text(volume.name),
                                      detail::report_flag(volume.has_active, volume.active),
                                      detail::report_release(volume.release), volume.empty,
                                      detail::report_maybe(volume.status)};
            })};
    });
}

inline Transaction Device::network_baseline(const DnsSettings &settings,
                                            std::optional<std::string_view> request_id) const {
    detail::NativeValues values;
    bigip_network_settings native{};
    native.service = "dns";
    if (settings.name_servers) {
        native.has_name_servers = true;
        native.name_servers = values.texts(Path(settings.name_servers->begin(), settings.name_servers->end()));
        native.name_server_count = settings.name_servers->size();
    }
    if (settings.search) {
        native.has_search = true;
        native.search = values.texts(Path(settings.search->begin(), settings.search->end()));
        native.search_count = settings.search->size();
    }
    const auto json = detail::network_json(native);
    return draft(request_id, [&](const char *id, bigip_transaction **tx, bigip_error **error) {
        return bigip_device_network_baseline(device_.get(), json.c_str(), id, tx, error);
    });
}

inline Transaction Device::network_baseline(const NtpSettings &settings,
                                            std::optional<std::string_view> request_id) const {
    detail::NativeValues values;
    bigip_network_settings native{};
    native.service = "ntp";
    if (settings.servers) {
        native.has_servers = true;
        native.servers = values.texts(Path(settings.servers->begin(), settings.servers->end()));
        native.server_count = settings.servers->size();
    }
    const auto json = detail::network_json(native);
    return draft(request_id, [&](const char *id, bigip_transaction **tx, bigip_error **error) {
        return bigip_device_network_baseline(device_.get(), json.c_str(), id, tx, error);
    });
}

// ---------------------------------------------------------------------------------------------
// Declarative Onboarding

/** An entry of a DO document, and the properties that it sets. */
struct OnboardingEntry {
    std::string class_id; /**< Class, such as `VLAN`. The tenant itself has `Tenant`. */
    std::optional<std::string> name; /**< Name. Empty for the tenant itself. */
    std::vector<std::string> properties; /**< The names of the properties. */
};

/** A change outside the document. Its kind tells which members it has. */
struct OnboardingSideEffect {
    /** `remove`, `may-remove` and `create` have `class_id` and `name`. `remove-communities` and
     *  `create-communities` have `count`. `other-communities` has `device` and `document`. `module`
     *  has `module`, `from` and `to`. */
    std::string kind;
    std::string text; /**< The change as a sentence. */
    std::optional<std::string> class_id; /**< Class. */
    std::optional<std::string> name; /**< Name. */
    std::uint64_t count = 0; /**< The number of SNMP communities. */
    std::uint64_t device = 0; /**< The number of SNMP communities on the device. */
    std::uint64_t document = 0; /**< The number of SNMP communities in the document. */
    std::optional<std::string> module; /**< Module. */
    std::optional<std::string> from; /**< Level of the module now. */
    std::optional<std::string> to; /**< Level of the module after the deployment. */
};

/** What a deployment of a DO document would change. It has names and no values. */
struct OnboardingPreview {
    std::vector<OnboardingEntry> requested; /**< The entries of the document. */
    std::string previous_state; /**< `applied` with entries in `previous`, `empty` or `unknown`. */
    std::vector<OnboardingEntry> previous; /**< The entries of the last document that DO deployed. */
    std::string observed_state; /**< `inspected` with entries in `observed`, or `refused`. */
    std::vector<OnboardingEntry> observed; /**< The entries that DO reads from the device. */
    std::optional<std::string> refusal_code; /**< Why DO did not read the device. */
    std::vector<std::string> refusal_reasons; /**< The reasons of the refusal. */
    std::vector<std::string> known_classes; /**< Each class of the document and of the last one. */
    /** What only the last document has. Empty if the last document is not known. */
    std::optional<std::vector<OnboardingEntry>> possible_restores;
    std::vector<OnboardingSideEffect> side_effects; /**< The changes outside the document. */
    bool side_effects_known = false; /**< False if `side_effects` has only the classes that the document names. */
    std::vector<std::string> unknown_variables; /**< Variables that the device does not have. DO refuses them. */
    std::map<std::string, std::string> wrong_variables; /**< Why the device does not permit a value, by variable. */

    /** Reads the JSON of Device::onboarding_preview_json(). */
    static OnboardingPreview parse(std::string_view json);
};

/** A value on the device or in the document. */
struct OnboardingValue {
    FieldState state; /**< State. */
    Value value; /**< Value of a known or opaque field. An address is text. */
};

/** A native field that the document sets. */
struct OnboardingField {
    std::vector<std::string> paths; /**< JSON pointers of the properties. Empty for an entry of the device only. */
    std::optional<Key> key; /**< The object. Empty if the document does not name it. */
    std::string field; /**< Name of the field, such as `mtu`. */
    std::string effect; /**< `same`, `change`, `create`, `extra`, `secret` or `unclear`. */
    /** Only for `unclear`: `no_name`, `packed`, `not_read`, `no_type` or `form`. */
    std::optional<std::string> reason;
    std::optional<OnboardingValue> now; /**< Value on the device. Empty for a secret. */
    std::optional<OnboardingValue> after; /**< Value in the document. Empty for a secret. */
};

/** A property that the library knows no native field for. */
struct OnboardingUnmapped {
    std::string class_id; /**< Class of the entry. */
    std::string path; /**< JSON pointer of the property. */
};

/** Each native field that a DO document sets. */
struct OnboardingChanges {
    std::vector<OnboardingField> fields; /**< The fields. */
    std::vector<OnboardingUnmapped> unmapped; /**< Properties without a known field. */

    /** Reads the JSON of Device::onboarding_changes_json(). */
    static OnboardingChanges parse(std::string_view json);
};

inline OnboardingPreview OnboardingPreview::parse(std::string_view json) {
    const auto entries = [](const bigip_onboarding_entry *items, std::size_t count) {
        return detail::report_items(items, count, [](const auto &entry) {
            return OnboardingEntry{detail::report_text(entry.class_id), detail::report_maybe(entry.name),
                                   detail::report_texts(entry.properties, entry.property_count)};
        });
    };
    return detail::report_parse<bigip_onboarding_preview_parse, bigip_onboarding_preview_free,
                                bigip_onboarding_preview>(json, [&](const auto *preview) {
        OnboardingPreview made;
        made.requested = entries(preview->requested, preview->requested_count);
        made.previous_state = detail::report_text(preview->previous_state);
        made.previous = entries(preview->previous, preview->previous_count);
        made.observed_state = detail::report_text(preview->observed_state);
        made.observed = entries(preview->observed, preview->observed_count);
        made.refusal_code = detail::report_maybe(preview->refusal_code);
        made.refusal_reasons = detail::report_texts(preview->refusal_reasons, preview->refusal_reason_count);
        made.known_classes = detail::report_texts(preview->known_classes, preview->known_class_count);
        if (preview->possible_restores_known) {
            made.possible_restores = entries(preview->possible_restores, preview->possible_restore_count);
        }
        made.side_effects = detail::report_items(
            preview->side_effects, preview->side_effect_count, [](const auto &effect) {
                return OnboardingSideEffect{
                    detail::report_text(effect.kind),    detail::report_text(effect.text),
                    detail::report_maybe(effect.class_id), detail::report_maybe(effect.name),
                    effect.count, effect.device, effect.document,
                    detail::report_maybe(effect.module), detail::report_maybe(effect.from),
                    detail::report_maybe(effect.to)};
            });
        made.side_effects_known = preview->side_effects_known;
        made.unknown_variables = detail::report_texts(preview->unknown_variables, preview->unknown_variable_count);
        for (std::size_t i = 0; i < preview->wrong_variable_count; ++i) {
            made.wrong_variables.emplace(preview->wrong_variables[i].name, preview->wrong_variables[i].reason);
        }
        return made;
    });
}

inline OnboardingChanges OnboardingChanges::parse(std::string_view json) {
    const auto value = [](const bigip_onboarding_value *read) {
        return read ? std::optional(OnboardingValue{static_cast<FieldState>(read->state), detail::value_of(read->value)})
                    : std::nullopt;
    };
    return detail::report_parse<bigip_onboarding_changes_parse, bigip_onboarding_changes_free,
                                bigip_onboarding_changes>(json, [&](const auto *changes) {
        OnboardingChanges made;
        made.fields = detail::report_items(changes->fields, changes->field_count, [&](const auto &field) {
            return OnboardingField{detail::report_texts(field.paths, field.path_count),
                                   field.key ? std::optional(detail::Handles::copy_key(field.key)) : std::nullopt,
                                   detail::report_text(field.field),
                                   detail::report_text(field.effect),
                                   detail::report_maybe(field.reason),
                                   value(field.now),
                                   value(field.after)};
        });
        made.unmapped = detail::report_items(changes->unmapped, changes->unmapped_count, [](const auto &one) {
            return OnboardingUnmapped{detail::report_text(one.class_id), detail::report_text(one.path)};
        });
        return made;
    });
}

// ---------------------------------------------------------------------------------------------
// Workloads and statistics

/** The state of an object or an entry that a workload writes. */
struct ObjectStatus {
    Key key; /**< The object, or the entry of an object. */
    std::string state; /**< `available`, `offline`, `absent` or `unknown`. */
    std::optional<std::string> no_status; /**< For `unknown`: `unsupported`, `denied`, `not-reported` or `other`. */
    std::optional<std::string> availability; /**< The word of the device. */
    std::optional<std::string> enabled; /**< The word of the device. A disabled object can be available. */
    std::optional<std::string> reason; /**< The reason that the device gives. */

    /** Reads the JSON of Device::workload_status_json(). */
    static std::vector<ObjectStatus> parse(std::string_view json);
};

/** The statistics of one object at one time. */
struct StatisticsSample {
    Key key; /**< The object, or the entry of an object. */
    std::string source; /**< Driver of the read. */
    std::optional<std::string> epoch; /**< It changes when the counters start again. */
    /** Time of the sample. Empty if the source gives no time. */
    std::optional<std::chrono::time_point<std::chrono::system_clock, std::chrono::nanoseconds>> time;
    std::map<std::string, Value> values; /**< Each value by the identifier of its statistic. */
};

/** A native row that does not belong to exactly one object of the view. */
struct StatisticsUnjoined {
    std::string kind; /**< Kind of the rows, such as `ltm/virtual`. */
    std::map<std::string, std::string> keys; /**< The keys of the row, by native name. */
    std::vector<Key> matches; /**< The objects that agree with the row. */
};

/** A value that does not fit its statistic. */
struct StatisticsRefused {
    Key key; /**< The object. */
    std::string statistic; /**< Identifier of the statistic. */
    std::string text; /**< The value, as the source wrote it. */
};

/** The statistics of the objects of one kind. */
struct Statistics {
    std::string authority; /**< Authority of the device. */
    std::vector<StatisticsSample> samples; /**< The samples. */
    std::vector<StatisticsUnjoined> unjoined; /**< Rows without one object. */
    std::vector<StatisticsRefused> refused; /**< Values that do not fit. */

    /** Reads the JSON of Device::statistics_json(). */
    static Statistics parse(std::string_view json);
};

inline std::vector<ObjectStatus> ObjectStatus::parse(std::string_view json) {
    return detail::report_parse<bigip_workload_status_parse, bigip_workload_status_free, bigip_workload_status>(
        json, [](const auto *status) {
            return detail::report_items(status->objects, status->object_count, [](const auto &one) {
                return ObjectStatus{detail::Handles::copy_key(one.key),   detail::report_text(one.state),
                                    detail::report_maybe(one.no_status),  detail::report_maybe(one.availability),
                                    detail::report_maybe(one.enabled),    detail::report_maybe(one.reason)};
            });
        });
}

inline Statistics Statistics::parse(std::string_view json) {
    const auto sample = [](const bigip_statistics_sample &read) {
        StatisticsSample made{detail::Handles::copy_key(read.key), detail::report_text(read.source),
                              detail::report_maybe(read.epoch), std::nullopt, {}};
        if (read.has_time) made.time.emplace(std::chrono::nanoseconds(read.time_unix_ns));
        for (std::size_t i = 0; i < read.value_count; ++i) {
            made.values.emplace(read.values[i].id, detail::value_of(read.values[i].value));
        }
        return made;
    };
    const auto unjoined = [](const bigip_statistics_unjoined &row) {
        StatisticsUnjoined made{detail::report_text(row.kind), {}, {}};
        for (std::size_t i = 0; i < row.key_count; ++i) made.keys.emplace(row.keys[i].name, row.keys[i].text);
        made.matches = detail::report_items(row.matches, row.match_count,
                                            [](const bigip_key *key) { return detail::Handles::copy_key(key); });
        return made;
    };
    return detail::report_parse<bigip_statistics_parse, bigip_statistics_free, bigip_statistics>(
        json, [&](const auto *read) {
            return Statistics{detail::report_text(read->authority),
                              detail::report_items(read->samples, read->sample_count, sample),
                              detail::report_items(read->unjoined, read->unjoined_count, unjoined),
                              detail::report_items(read->refused, read->refused_count, [](const auto &field) {
                                  return StatisticsRefused{detail::Handles::copy_key(field.key),
                                                           detail::report_text(field.statistic),
                                                           detail::report_text(field.text)};
                              })};
        });
}

inline ConfigSyncGroup Device::config_sync_group(std::string_view group, const Call &call) const {
    return ConfigSyncGroup::parse(config_sync_group_json(group, call));
}
inline Statistics Device::statistics(const View &view, std::string_view kind, const Call &call) const {
    return Statistics::parse(statistics_json(view, kind, call));
}
inline OnboardingPreview Device::onboarding_preview(std::string_view document, const Call &call) const {
    return OnboardingPreview::parse(onboarding_preview_json(document, call));
}
inline OnboardingChanges Device::onboarding_changes(std::string_view document, const Call &call) const {
    return OnboardingChanges::parse(onboarding_changes_json(document, call));
}
inline std::vector<ObjectStatus> Device::workload_status(std::string_view document, std::string_view placement,
                                                         const Call &call) const {
    return ObjectStatus::parse(workload_status_json(document, placement, call));
}

}

#endif
