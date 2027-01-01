// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_BINDING_REPORT_H
#define BIGIP_BINDING_REPORT_H

#include "control.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * @brief The reports of a device, a run, an estate, ConfigSync, Declarative Onboarding, a workload and
 * statistics as structs.
 *
 * Some functions give their report as JSON text. The parser of the report reads that text, and also a
 * text that the program stored. It does no I/O, and keeps no pointer to the text. The report lends
 * each text, array and key that it has, until its free function. A list without items is NULL with the
 * count 0.
 *
 * A parser fails with `bigip.c.argument` if the text is not the JSON of its report.
 *
 * ```c
 * // Print the phase of each device of a stage.
 * char *json = NULL;
 * bigip_stages *found = NULL;
 * if (bigip_estate_status(estate, id, call, &json, &error) == BIGIP_SUCCEEDED &&
 *     bigip_stages_parse(json, &found, &error) == BIGIP_SUCCEEDED) {
 *     const bigip_stage *stage = &found->stages[0];
 *     for (size_t i = 0; i < stage->participant_count; i++) {
 *         printf("%s: %s\n", stage->participants[i].name, stage->participants[i].phase);
 *     }
 * }
 * bigip_stages_free(found);
 * bigip_text_free(json);
 * ```
 */

/** @name ConfigSync
 * @{ */

/** The identifier of one commit in a device group. */
typedef struct {
    const char *originator; /**< Full name of the device that made the change. */
    uint64_t id; /**< Number of the commit. */
    uint64_t device_data_id; /**< Number of the data of the device. */
    uint64_t timestamp; /**< Native time stamp. It has no meaning outside the device group. */
} bigip_config_sync_revision;

/** A device of a group, and its commit. */
typedef struct {
    const char *name; /**< Full name of the device. */
    const bigip_config_sync_revision *revision; /**< Its commit, or NULL if it is not known. */
} bigip_config_sync_member;

/** A device group, as one of its devices sees it. */
typedef struct {
    const char *group; /**< Full path of the group. */
    const char *local; /**< Full name of the device that gave the answer. */
    bool has_auto_sync; /**< False if the device did not give `auto_sync`. */
    bool auto_sync; /**< The group synchronises without a command. */
    bool has_full_load_on_sync; /**< False if the device did not give `full_load_on_sync`. */
    bool full_load_on_sync; /**< Each push loads the full configuration. */
    const char *kind; /**< `sync-only` or `sync-failover`, or NULL if it is not known. */
    const bigip_config_sync_member *members; /**< The devices. */
    size_t member_count; /**< The number of devices. */
} bigip_config_sync_group;

/** An authority of the estate, and the device behind it. */
typedef struct {
    const char *authority; /**< Authority. */
    const char *device; /**< Full name of the device. */
} bigip_config_sync_peer;

/** A device group with all its peers, and the commit that each of them must have. */
typedef struct {
    const char *group; /**< Full path of the group. */
    const bigip_config_sync_peer *peers; /**< All the peers. */
    size_t peer_count; /**< The number of peers. */
    bigip_config_sync_revision expected; /**< The commit. */
} bigip_config_sync_target;

/** A push of the commit of one device to its full group. */
typedef struct {
    const char *writer; /**< Authority of the device that has the new commit. */
    bigip_config_sync_revision previous; /**< The commit that all the peers had before the change. */
    bigip_config_sync_target target; /**< The group, and the new commit. */
} bigip_config_sync_intent;

/** The answer of one peer. */
typedef struct {
    const char *authority; /**< Authority of the peer. */
    bigip_config_sync_group status; /**< The group, as this peer sees it. */
} bigip_config_sync_answer;

/** What each peer reports. */
typedef struct {
    bigip_config_sync_revision expected; /**< The commit that each peer must have. */
    const bigip_config_sync_answer *answers; /**< The answer of each peer. */
    size_t answer_count; /**< The number of answers. */
    bool converged; /**< True if each peer has the expected commit. */
} bigip_config_sync_evidence;

/** An authority that stops a push, and the reason. */
typedef struct {
    const char *authority; /**< Authority. */
    const char *reason; /**< `membership`, `group-policy` or `revision`. */
} bigip_config_sync_blocked;

/** Whether a push can start, and why not. */
typedef struct {
    bigip_config_sync_intent intent; /**< The push. */
    bigip_config_sync_evidence evidence; /**< What each peer reports now. */
    const bigip_config_sync_blocked *blocked; /**< Each authority that stops the push. */
    size_t blocked_count; /**< The number of those authorities. */
    bool receiving_peers_can_save; /**< A peer that receives the configuration can also save it. */
    bool ready; /**< True if the push can start. */
} bigip_config_sync_preview;

/** One push in the journal. */
typedef struct {
    const char *id; /**< Identifier of the push. */
    bigip_config_sync_intent intent; /**< The push. */
    const char *state; /**< `attempted` or `acknowledged` without a result, `not-sent` or `satisfied`. */
    bool acknowledged; /**< The device took the command. It does not tell that the peers have the commit. */
    const bigip_config_sync_evidence *evidence; /**< What the peers reported at the end, or NULL. */
} bigip_config_sync_record;

/** What the peers of one writer report before a stage. */
typedef struct {
    const char *writer; /**< Authority of the writer. */
    bigip_config_sync_evidence evidence; /**< What each peer of its group reports. */
} bigip_config_sync_writer;

/** The groups that a stage writes. */
typedef struct {
    const bigip_config_sync_writer *writers; /**< Each writer with its group. */
    size_t writer_count; /**< The number of writers. */
} bigip_config_sync_writers;

/** Reads the JSON of bigip_device_config_sync_group(). */
bigip_result bigip_config_sync_group_parse(const char *json, bigip_config_sync_group **group,
                                           bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_config_sync_group_free(bigip_config_sync_group *group);
/** Reads the JSON of bigip_estate_config_sync_preview(). */
bigip_result bigip_config_sync_preview_parse(const char *json, bigip_config_sync_preview **preview,
                                             bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_config_sync_preview_free(bigip_config_sync_preview *preview);
/** Reads the JSON of bigip_estate_config_sync_apply() or bigip_estate_config_sync_status().
 *  The record is NULL if the journal does not have the request. */
bigip_result bigip_config_sync_record_parse(const char *json, bigip_config_sync_record **record,
                                            bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_config_sync_record_free(bigip_config_sync_record *record);
/** Reads the JSON of bigip_estate_transaction_sync_preview(). */
bigip_result bigip_config_sync_writers_parse(const char *json, bigip_config_sync_writers **writers,
                                             bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_config_sync_writers_free(bigip_config_sync_writers *writers);

/** Gives the JSON of a push for bigip_estate_config_sync_preview() and bigip_estate_config_sync_apply().
 *  Free it with bigip_text_free(). */
bigip_result bigip_config_sync_intent_json(const bigip_config_sync_intent *intent, char **json,
                                           bigip_error **error);
/** Gives the JSON of a group for bigip_estate_transaction_sync_group(). Free it with bigip_text_free(). */
bigip_result bigip_config_sync_target_json(const bigip_config_sync_target *target, char **json,
                                           bigip_error **error);

/** @} */

/** @name Stages of an estate
 * @{ */

/** One device of a stage. */
typedef struct {
    const char *name; /**< Authority. */
    const char *phase; /**< `preparing`, `prepared`, `aborted`, `switched`, `refused`, `in-doubt` or `reverted`. */
} bigip_stage_participant;

/** The first failure of a stage. */
typedef struct {
    const char *name; /**< Authority of the device. */
    const char *code; /**< Stable code of the error. */
    const char *message; /**< Error, as text for people. */
} bigip_stage_failure;

/** A device group that a stage keeps for itself. */
typedef struct {
    const char *writer; /**< Authority of the writer. */
    bigip_config_sync_target before; /**< The group, with the commit of its peers before the stage. */
    const char *traffic_group; /**< The traffic group, or NULL for a group that only synchronises. */
    const bigip_config_sync_revision *expected; /**< The commit of the stage, or NULL before it exists. */
    const bigip_config_sync_evidence *evidence; /**< What each peer reported, or NULL before that. */
    const char *serving; /**< The authority that had the traffic at the last check, or NULL. */
} bigip_stage_reservation;

/** The decision of a person to end a stage that no recovery can finish. */
typedef struct {
    const char *actor; /**< Who decided. */
    const char *reason; /**< Why. */
    int64_t at; /**< When, as seconds since 1970. */
} bigip_stage_closure;

/** What the journal knows about a stage. */
typedef struct {
    const char *id; /**< Identifier of the stage. */
    const char *state; /**< `preparing`, `prepared`, `decided`, `committed`, `aborted` or `partial`. */
    uint64_t epoch; /**< It increases when another coordinator continues the stage. */
    bool decided; /**< True after the decision to switch. */
    const bigip_stage_participant *participants; /**< The devices, in the order of the switches. */
    size_t participant_count; /**< The number of devices. */
    const bigip_stage_failure *first_failure; /**< The first failure, or NULL. */
    const char *workload_approval; /**< Digest of the approved workload, or NULL. */
    const bigip_stage_reservation *reservations; /**< The device groups that the stage keeps. */
    size_t reservation_count; /**< The number of those groups. */
    const bigip_stage_closure *closed; /**< The decision to end the stage, or NULL. */
} bigip_stage;

/** The stages of one answer. */
typedef struct {
    const bigip_stage *stages; /**< The stages. */
    size_t stage_count; /**< 0 if the journal does not have the stage. */
} bigip_stages;

/** One field before the change, after the change, and in the readback. */
typedef struct {
    const char *path; /**< Path of the field. */
    const char *baseline; /**< Value before the change, as text. */
    const char *after; /**< Value of the plan, as text. */
    const char *current; /**< Value in the readback, as text. */
    const char *standing; /**< `after`, `baseline`, `other`, `another-form` or `not-proven`. */
} bigip_audited_field;

/** The readback of a commit, with its verdict. */
typedef struct {
    const bigip_key *key; /**< The object that the change goes through. */
    const char *attempt; /**< Identifier of the attempt. */
    /** `committed`, `incomplete`, `drifted`, `integrity`, `not-committed`, `satisfied`, `readback-only`
     *  or `in-doubt`. */
    const char *verdict;
    const char *source; /**< Driver of the read. */
    bool has_revision; /**< False if the read has no revision. */
    uint64_t revision; /**< Revision of the object. */
    bool has_fence_generation; /**< False if the route has no fence. */
    uint64_t fence_generation; /**< Revision of the fence. */
    const bigip_audited_field *fields; /**< Each field. */
    size_t field_count; /**< The number of fields. */
} bigip_commit_audit;

/** The result of one device of a stage. */
typedef struct {
    const char *name; /**< Authority. */
    const char *run; /**< Identifier of its run. */
    bool committed; /**< True if the change is on the device. */
    const char *attempt; /**< Identifier of the attempt, or NULL. */
    const bigip_commit_audit *audit; /**< The readback, or NULL if there was none. */
} bigip_stage_outcome;

/** The result of each device. */
typedef struct {
    const bigip_stage_outcome *outcomes; /**< The results, in the order of the switches. */
    size_t outcome_count; /**< The number of devices. */
} bigip_stage_outcomes;

/** A virtual server on one device. */
typedef struct {
    const char *authority; /**< Authority of the device. */
    const char *virtual_server; /**< Full path of the virtual server. */
} bigip_stage_listener;

/** A DNS pool and its virtual servers. */
typedef struct {
    const char *pool; /**< Full path of the DNS pool. */
    const bigip_stage_listener *listeners; /**< The virtual servers. */
    size_t listener_count; /**< The number of virtual servers. */
} bigip_stage_cohort;

/** A serving path, with its two cohorts. */
typedef struct {
    const char *path; /**< Name of the path. */
    const char *dns; /**< Authority of the DNS device. */
    bigip_stage_cohort live; /**< The cohort that gets the traffic. */
    bigip_stage_cohort idle; /**< The cohort that gets no traffic, and that the stage changes. */
} bigip_stage_path;

/** The serving paths of a stage. */
typedef struct {
    const bigip_stage_path *paths; /**< The paths. */
    size_t path_count; /**< The number of paths. */
} bigip_stage_paths;

/** The preview of one device of a stage. */
typedef struct {
    const char *name; /**< Authority. */
    const bigip_preview *preview; /**< Its preview. The report owns it: do not free it. */
} bigip_stage_participant_preview;

/** The preview of a stage. */
typedef struct {
    const char *guarantee; /**< `mixed-versions` or `atomic-for-traffic`. */
    /** The authorities in the order of the switches for `mixed-versions`, and the serving paths for
     *  `atomic-for-traffic`. */
    const char *const *names;
    size_t name_count; /**< The number of names. */
    const bigip_stage_participant_preview *participants; /**< The preview of each device. */
    size_t participant_count; /**< The number of devices. */
    const char *approval; /**< Digest for bigip_estate_transaction_commit_approved_workload(), or NULL. */
    const bigip_config_sync_writer *writers; /**< The device groups that the stage writes. */
    size_t writer_count; /**< The number of those groups. */
} bigip_stage_preview;

/** Reads the JSON of bigip_estate_status(), bigip_estate_recover(), bigip_estate_close(),
 *  bigip_prepared_estate_stop(), bigip_estate_transaction_workload_status() or
 *  bigip_estate_transaction_recover_workload(). JSON null gives no stage. */
bigip_result bigip_stages_parse(const char *json, bigip_stages **stages, bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_stages_free(bigip_stages *stages);
/** Reads the JSON of bigip_estate_transaction_commit(), bigip_prepared_estate_commit() or
 *  bigip_estate_transaction_commit_approved_workload(). */
bigip_result bigip_stage_outcomes_parse(const char *json, bigip_stage_outcomes **outcomes,
                                        bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_stage_outcomes_free(bigip_stage_outcomes *outcomes);
/** Reads the JSON of bigip_estate_transaction_cohorts(). */
bigip_result bigip_stage_paths_parse(const char *json, bigip_stage_paths **paths, bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_stage_paths_free(bigip_stage_paths *paths);
/** Does the same as bigip_estate_transaction_preview(), and gives a struct. The preview of each device
 *  also has the full error of each blocker. */
bigip_result bigip_stage_preview_read(bigip_estate_tx *tx, const bigip_call *call,
                                      bigip_stage_preview **preview, bigip_error **error);
/** Frees the report and its previews. NULL is safe. */
void bigip_stage_preview_free(bigip_stage_preview *preview);

/** @} */

/** @name Declarative Onboarding
 * @{ */

/** An entry of a DO document, and the properties that it sets. */
typedef struct {
    const char *class_id; /**< Class, such as `VLAN`. The tenant itself has `Tenant`. */
    const char *name; /**< Name, or NULL for the tenant itself. */
    const char *const *properties; /**< The names of the properties. */
    size_t property_count; /**< The number of properties. */
} bigip_onboarding_entry;

/** A change outside the document. Its kind tells which members it has. */
typedef struct {
    /** `remove`, `may-remove` and `create` have `class_id` and `name`. `remove-communities` and
     *  `create-communities` have `count`. `other-communities` has `device` and `document`. `module`
     *  has `module`, `from` and `to`. */
    const char *kind;
    const char *text; /**< The change as a sentence. */
    const char *class_id; /**< Class, or NULL. */
    const char *name; /**< Name, or NULL. */
    uint64_t count; /**< The number of SNMP communities. */
    uint64_t device; /**< The number of SNMP communities on the device. */
    uint64_t document; /**< The number of SNMP communities in the document. */
    const char *module; /**< Module, or NULL. */
    const char *from; /**< Level of the module now, or NULL. */
    const char *to; /**< Level of the module after the deployment, or NULL. */
} bigip_onboarding_side_effect;

/** A database variable with a value that the device does not permit. */
typedef struct {
    const char *name; /**< Variable. */
    const char *reason; /**< Why the device does not permit the value. */
} bigip_onboarding_wrong_variable;

/** What a deployment of a DO document would change. It has names and no values. */
typedef struct {
    const bigip_onboarding_entry *requested; /**< The entries of the document. */
    size_t requested_count; /**< The number of entries. */
    const char *previous_state; /**< `applied` with entries in `previous`, `empty` or `unknown`. */
    const bigip_onboarding_entry *previous; /**< The entries of the last document that DO deployed. */
    size_t previous_count; /**< The number of those entries. */
    const char *observed_state; /**< `inspected` with entries in `observed`, or `refused`. */
    const bigip_onboarding_entry *observed; /**< The entries that DO reads from the device. */
    size_t observed_count; /**< The number of those entries. */
    const char *refusal_code; /**< Why DO did not read the device, or NULL. */
    const char *const *refusal_reasons; /**< The reasons of the refusal. */
    size_t refusal_reason_count; /**< The number of reasons. */
    const char *const *known_classes; /**< Each class of the document and of the last one. */
    size_t known_class_count; /**< The number of classes. */
    bool possible_restores_known; /**< False if the last document is not known. */
    const bigip_onboarding_entry *possible_restores; /**< What only the last document has. */
    size_t possible_restore_count; /**< The number of those entries. */
    const bigip_onboarding_side_effect *side_effects; /**< The changes outside the document. */
    size_t side_effect_count; /**< The number of those changes. */
    bool side_effects_known; /**< False if `side_effects` has only the classes that the document names. */
    const char *const *unknown_variables; /**< Variables that the device does not have. DO refuses them. */
    size_t unknown_variable_count; /**< The number of those variables. */
    const bigip_onboarding_wrong_variable *wrong_variables; /**< Values that the device does not permit. */
    size_t wrong_variable_count; /**< The number of those values. */
} bigip_onboarding_preview;

/** A value on the device or in the document. */
typedef struct {
    bigip_field_state state; /**< State. */
    bigip_data value; /**< Value of a KNOWN or OPAQUE field. An address is text. */
} bigip_onboarding_value;

/** A native field that the document sets. */
typedef struct {
    const char *const *paths; /**< JSON pointers of the properties that set the field. */
    size_t path_count; /**< 0 for an entry that only the device has. */
    const bigip_key *key; /**< The object, or NULL if the document does not name it. */
    const char *field; /**< Name of the field, such as `mtu`. */
    const char *effect; /**< `same`, `change`, `create`, `extra`, `secret` or `unclear`. */
    /** Only for `unclear`: `no_name`, `packed`, `not_read`, `no_type` or `form`. NULL if there is none. */
    const char *reason;
    const bigip_onboarding_value *now; /**< Value on the device. NULL if there is none, and for a secret. */
    const bigip_onboarding_value *after; /**< Value in the document. NULL if there is none, and for a secret. */
} bigip_onboarding_field;

/** A property that the library knows no native field for. */
typedef struct {
    const char *class_id; /**< Class of the entry. */
    const char *path; /**< JSON pointer of the property. */
} bigip_onboarding_unmapped;

/** Each native field that a DO document sets. */
typedef struct {
    const bigip_onboarding_field *fields; /**< The fields. */
    size_t field_count; /**< The number of fields. */
    const bigip_onboarding_unmapped *unmapped; /**< Properties without a known field. */
    size_t unmapped_count; /**< The number of those properties. */
} bigip_onboarding_changes;

/** Reads the JSON of bigip_device_onboarding_preview(). */
bigip_result bigip_onboarding_preview_parse(const char *json, bigip_onboarding_preview **preview,
                                            bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_onboarding_preview_free(bigip_onboarding_preview *preview);
/** Reads the JSON of bigip_device_onboarding_changes(). */
bigip_result bigip_onboarding_changes_parse(const char *json, bigip_onboarding_changes **changes,
                                            bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_onboarding_changes_free(bigip_onboarding_changes *changes);

/** @} */

/** @name Workloads and statistics
 * @{ */

/** The state of an object or an entry that a workload writes. */
typedef struct {
    const bigip_key *key; /**< The object, or the entry of an object. */
    const char *state; /**< `available`, `offline`, `absent` or `unknown`. */
    const char *no_status; /**< Only for `unknown`: `unsupported`, `denied`, `not-reported` or `other`. */
    const char *availability; /**< The word of the device, or NULL. */
    const char *enabled; /**< The word of the device, or NULL. A disabled object can be available. */
    const char *reason; /**< The reason that the device gives, or NULL. */
} bigip_workload_object;

/** The state of each object and entry that a workload writes. */
typedef struct {
    const bigip_workload_object *objects; /**< The objects and entries. */
    size_t object_count; /**< The number of them. */
} bigip_workload_status;

/** A statistic and its value. */
typedef struct {
    const char *id; /**< Identifier of the statistic in the catalogue. */
    bigip_data value; /**< INTEGER or TEXT. */
} bigip_statistic;

/** The statistics of one object at one time. */
typedef struct {
    const bigip_key *key; /**< The object, or the entry of an object. */
    const char *source; /**< Driver of the read. */
    const char *epoch; /**< It changes when the counters start again. NULL if it is not known. */
    bool has_time; /**< False if the source gives no time. */
    int64_t time_unix_ns; /**< Time of the sample, as nanoseconds since 1970. */
    const bigip_statistic *values; /**< The values. */
    size_t value_count; /**< The number of values. */
} bigip_statistics_sample;

/** One key of a native row. */
typedef struct {
    const char *name; /**< Native name. */
    const char *text; /**< Text of the key. */
} bigip_statistics_native_key;

/** A native row that does not belong to exactly one object of the view. */
typedef struct {
    const char *kind; /**< Kind of the rows, such as `ltm/virtual`. */
    const bigip_statistics_native_key *keys; /**< The keys of the row. */
    size_t key_count; /**< The number of keys. */
    const bigip_key *const *matches; /**< The objects that agree with the row. */
    size_t match_count; /**< 0 if no object agrees. */
} bigip_statistics_unjoined;

/** A value that does not fit its statistic. */
typedef struct {
    const bigip_key *key; /**< The object. */
    const char *statistic; /**< Identifier of the statistic. */
    const char *text; /**< The value, as the source wrote it. */
} bigip_statistics_refused;

/** The statistics of the objects of one kind. */
typedef struct {
    const char *authority; /**< Authority of the device. */
    const bigip_statistics_sample *samples; /**< The samples. */
    size_t sample_count; /**< The number of samples. */
    const bigip_statistics_unjoined *unjoined; /**< Rows without one object. */
    size_t unjoined_count; /**< The number of those rows. */
    const bigip_statistics_refused *refused; /**< Values that do not fit. */
    size_t refused_count; /**< The number of those values. */
} bigip_statistics;

/** Reads the JSON of bigip_device_workload_status(). */
bigip_result bigip_workload_status_parse(const char *json, bigip_workload_status **status,
                                         bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_workload_status_free(bigip_workload_status *status);
/** Reads the JSON of bigip_device_statistics(). */
bigip_result bigip_statistics_parse(const char *json, bigip_statistics **statistics, bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_statistics_free(bigip_statistics *statistics);

/** @} */

/** @name State of a device
 * @{ */

/** The answer of a device to its first password. */
typedef struct {
    const char *state; /**< `active`, `expired` or `unconfirmed`. */
    uint16_t http_status; /**< HTTP status of the answer. */
} bigip_first_contact;

/** What a device says about its own start. */
typedef struct {
    const char *mcp_phase; /**< Phase of the configuration service, or NULL if it is not known. */
    bool has_config; /**< False if the device did not give `config`. */
    bool config; /**< The device can take changes of its configuration. */
    bool has_license; /**< False if the device did not give `license`. */
    bool license; /**< The device can take licence commands. It is also true without a licence. */
    bool has_provision; /**< False if the device did not give `provision`. */
    bool provision; /**< The device can take changes of its modules. */
    bool configuration_ready; /**< True if the device can take a change now. */
} bigip_baseline_readiness;

/** The licence of a device. A member is NULL if the device did not give it. */
typedef struct {
    const char *licensed_version; /**< Version of the licence. */
    const char *platform_id; /**< Platform. */
    const char *license_end_date; /**< Last day of the licence, as the device writes it. */
    const char *service_check_date; /**< Day of the service check, as the device writes it. */
} bigip_license_status;

/** The management DNS or NTP lists. In a change, a list that is not given stays as it is. */
typedef struct {
    const char *service; /**< `dns`, or `ntp`. */
    bool has_name_servers; /**< True if `name_servers` is given. Only for `dns`. */
    const char *const *name_servers; /**< Addresses of the DNS servers, in order. */
    size_t name_server_count; /**< The number of DNS servers. */
    bool has_search; /**< True if `search` is given. Only for `dns`. */
    const char *const *search; /**< Search domains, in order. */
    size_t search_count; /**< The number of search domains. */
    bool has_servers; /**< True if `servers` is given. Only for `ntp`. */
    const char *const *servers; /**< Addresses or names of the NTP servers, in order. */
    size_t server_count; /**< The number of NTP servers. */
} bigip_network_settings;

/** A product with its version and its build. */
typedef struct {
    const char *product; /**< Product, such as `BIG-IP`. */
    const char *version; /**< Version. */
    const char *build; /**< Build. */
} bigip_software_release;

/** A software image on a device. */
typedef struct {
    const char *name; /**< Name of the ISO file. */
    const bigip_software_release *release; /**< Its release, or NULL if it is not known. */
    bool has_verified; /**< False if the device did not give `verified`. */
    bool verified; /**< The device checked the image, and it is good. */
} bigip_software_image;

/** A boot volume. */
typedef struct {
    const char *name; /**< Name, such as `HD1.2`. */
    bool has_active; /**< False if the device did not give `active`. */
    bool active; /**< The device runs from this volume. */
    const bigip_software_release *release; /**< Its release, or NULL if there is none. */
    bool empty; /**< The device says that the volume has no software. */
    const char *status; /**< State of the last installation, such as `complete`, or NULL. */
} bigip_software_volume;

/** The software images and the boot volumes of a device. */
typedef struct {
    const bigip_software_image *images; /**< The images. */
    size_t image_count; /**< The number of images. */
    const bigip_software_volume *volumes; /**< The volumes. */
    size_t volume_count; /**< The number of volumes. */
} bigip_software_inventory;

/** Reads the JSON of bigip_device_first_contact(). */
bigip_result bigip_first_contact_parse(const char *json, bigip_first_contact **contact, bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_first_contact_free(bigip_first_contact *contact);
/** Reads the JSON of bigip_device_baseline_readiness(). */
bigip_result bigip_baseline_readiness_parse(const char *json, bigip_baseline_readiness **readiness,
                                            bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_baseline_readiness_free(bigip_baseline_readiness *readiness);
/** Reads the JSON of bigip_device_license_status(). */
bigip_result bigip_license_status_parse(const char *json, bigip_license_status **status, bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_license_status_free(bigip_license_status *status);
/** Reads the JSON of bigip_device_network_settings(). */
bigip_result bigip_network_settings_parse(const char *json, bigip_network_settings **settings,
                                          bigip_error **error);
/** Frees the report. NULL is safe. Do not use it for a struct that the program made. */
void bigip_network_settings_free(bigip_network_settings *settings);
/** Gives the JSON of a change for bigip_device_network_baseline(). Free it with bigip_text_free(). */
bigip_result bigip_network_settings_json(const bigip_network_settings *settings, char **json,
                                         bigip_error **error);
/** Reads the JSON of bigip_device_software_inventory(). */
bigip_result bigip_software_inventory_parse(const char *json, bigip_software_inventory **inventory,
                                            bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_software_inventory_free(bigip_software_inventory *inventory);

/** @} */

/** @name Runs
 * @{ */

/** An object that the change of a run in doubt can have made. */
typedef struct {
    const bigip_key *key; /**< The object. */
    bool has_generation; /**< False if the device did not give `generation`. */
    uint64_t generation; /**< Generation of the object. */
} bigip_run_object;

/** What a device shows for a run in doubt. */
typedef struct {
    const char *run; /**< Identifier of the run. */
    const bigip_key *target; /**< The object that the run changes. */
    const bigip_run_object *present; /**< The objects that the change can have made. */
    size_t present_count; /**< The number of those objects. */
    int64_t close_after; /**< When bigip_run_close() can end the run, as seconds since 1970. */
    const char *digest; /**< Digest for bigip_run_close(). */
} bigip_run_evidence;

/** The decision of a person to end a run in doubt. */
typedef struct {
    const char *actor; /**< Who decided. */
    const char *reason; /**< Why. */
    int64_t at; /**< When, as seconds since 1970. */
    const char *digest; /**< Digest of the evidence that the person saw. */
} bigip_run_closure;

/** Reads the JSON of bigip_run_review(). */
bigip_result bigip_run_evidence_parse(const char *json, bigip_run_evidence **evidence, bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_run_evidence_free(bigip_run_evidence *evidence);
/** Reads the JSON of bigip_run_status_closed(). That function gives NULL for a run that nobody ended. */
bigip_result bigip_run_closure_parse(const char *json, bigip_run_closure **closure, bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_run_closure_free(bigip_run_closure *closure);
/** Reads the JSON of bigip_outcome_audit(). That function gives NULL for a run without an audit. */
bigip_result bigip_commit_audit_parse(const char *json, bigip_commit_audit **audit, bigip_error **error);
/** Frees the report. NULL is safe. */
void bigip_commit_audit_free(bigip_commit_audit *audit);

/** @} */

#ifdef __cplusplus
}
#endif

#endif
