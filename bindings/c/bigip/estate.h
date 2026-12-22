// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_ESTATE_H
#define TCL_LSP_BIGIP_BINDING_ESTATE_H

#include "call.h"
#include "model.h"
#include "secret.h"
#include "transport.h"
#include "adaptor.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Estate layer: previews and rehearsals of an estate, and the secrets that its agents must
 * supply.
 * The rules of bigip.h for memory and errors apply. Include bigip.h to get all the layers.
 */

/** Estate preview. */
typedef struct bigip_estate_preview bigip_estate_preview;

/** Action that a step must do to the observed object. */
typedef uint32_t bigip_preview_action;
enum { BIGIP_PREVIEW_CREATE = 1, BIGIP_PREVIEW_UPDATE, BIGIP_PREVIEW_ALREADY_SATISFIED, BIGIP_PREVIEW_BLOCKED };

/** One step of an estate preview. */
typedef struct {
    bigip_plan_object object; /**< Object to change. */
    bigip_preview_action action; /**< Action that is necessary. */
    bool activation; /**< True if the step sends traffic to the object. */
    size_t requires_count; /**< Number of objects that must be ready first. */
    bigip_bytes reason; /**< Reason why the step is blocked, or empty. */
} bigip_preview_step;

/**
 * @anchor fixture_preview_c
 * Compares the manifest and the observations of a fixture document in JSON. It does not
 * connect to a device. Free the preview with bigip_fixture_preview_free(). See
 * @ref c_estate_example.
 */
const bigip_estate_preview *bigip_fixture_preview(bigip_bytes document, char **error);

/** Reader for one authority. Set the session or the archive, but not the two. */
typedef struct {
    bigip_bytes authority; /**< Name of the authority in the manifest. */
    const bigip_session *session; /**< Open session, or NULL. */
    const bigip_archive *archive; /**< Open archive, or NULL. */
} bigip_estate_reader;

/** Read that failed during a preview. */
typedef struct {
    bigip_plan_object object; /**< Object that the library did not read. */
    bigip_bytes message; /**< Failure, as text for people. */
    bigip_bytes classification; /**< Class of the reply from the device, or empty. */
    bigip_bytes delivery; /**< What is known about the delivery of the request, or empty. */
} bigip_preview_diagnostic;

/**
 * @anchor estate_preview_readers_c
 * Compares an estate manifest in JSON with the readers of its authorities. No reader reports
 * an owner or proves absence. Thus an object that differs or does not exist is blocked.
 * Keep the readers open during the call. The preview stays valid after you free them. Free it with
 * bigip_fixture_preview_free(). See @ref c_estate_readers_example.
 */
const bigip_estate_preview *bigip_estate_preview_readers(bigip_bytes manifest,
    const bigip_estate_reader *readers, size_t count, char **error);

/**
 * @anchor drivers_preview_c
 * Compares an estate manifest in JSON with the devices and archives of its authorities. The set has
 * one REST, tmsh or archive driver for each authority. No driver reports an owner or proves
 * absence. Thus an object that differs or does not exist is blocked. A read that fails is a
 * diagnostic. Free the preview with bigip_fixture_preview_free().
 * The providers give the password of the account, and can be NULL. The call can be NULL.
 * See @ref c_estate_readers_example.
 */
bigip_result bigip_drivers_preview(const bigip_drivers *drivers, const bigip_providers *providers,
                                   bigip_bytes manifest, const bigip_call *call,
                                   bigip_estate_preview **preview, bigip_error **error);

/** Copies the number of reads that failed. */
bool bigip_estate_preview_diagnostic_count(const bigip_estate_preview *preview, size_t *output);

/** Copies one failed read. The first index is 0. */
bool bigip_estate_preview_diagnostic_at(const bigip_estate_preview *preview, size_t index,
                                      bigip_preview_diagnostic *output);

/** Frees a preview and its text. NULL is safe. */
void bigip_fixture_preview_free(const bigip_estate_preview *preview);

/** Copies the number of steps. */
bool bigip_fixture_preview_count(const bigip_estate_preview *preview, size_t *output);

/** Copies one step. Each step comes after the objects that it depends on. */
bool bigip_fixture_preview_at(const bigip_estate_preview *preview, size_t index, bigip_preview_step *output);

/** Copies the identity of one object that a step depends on. */
bool bigip_fixture_preview_dependency_at(const bigip_estate_preview *preview, size_t index,
                                          size_t dependency, bigip_plan_object *output);

/** Result of the checks before a fixture deployment. */
typedef struct bigip_fixture_check bigip_fixture_check;
/** Result of a fixture deployment. */
typedef struct bigip_fixture_outcome bigip_fixture_outcome;

/** One reason why a deployment is not safe. */
typedef struct {
    bigip_plan_object object; /**< Object with the problem, if has_object is true. */
    bool has_object; /**< False if the reason applies to the full estate. */
    bigip_bytes reason; /**< Reason, as text for people. */
} bigip_fixture_blocker;

/**
 * Phase that the transaction reached. BIGIP_FIXTURE_ROLLBACK means that the rollback is not
 * complete.
 */
typedef uint32_t bigip_fixture_mode;
enum { BIGIP_FIXTURE_APPLY = 1, BIGIP_FIXTURE_ROLLBACK, BIGIP_FIXTURE_COMPLETE, BIGIP_FIXTURE_ROLLED_BACK };

/** Phase, failure and number of records of a fixture deployment. */
typedef struct {
    bigip_fixture_mode mode; /**< Phase that the transaction reached. */
    bigip_bytes failure; /**< Failure, or empty. */
    size_t write_count; /**< Number of writes that the transaction tried. */
    size_t pending_count; /**< Number of objects that the rollback did not put back. */
    size_t observation_count; /**< Number of final observations. */
} bigip_fixture_info;

/** One write that the transaction tried. */
typedef struct {
    bigip_plan_object object; /**< Object to change. */
    bool restoring; /**< True if the write puts back an earlier state. */
    bool applied; /**< False if the fixture refused the write. */
} bigip_fixture_receipt;

/** Final state of one object in the fixture. */
typedef struct {
    bigip_plan_object object; /**< Object. */
    bigip_read_status state; /**< State of the observation. See BIGIP_READ_UNKNOWN. */
    bigip_bytes revision; /**< Revision, or empty. */
    bigip_bytes owner; /**< Owner, if has_owner is true. */
    bool has_owner; /**< True if the observation names an owner. */
    bool restorable; /**< True if the configuration is sufficient to put the object back. */
    bigip_bytes configuration_json; /**< JSON configuration of an object that is present. */
} bigip_fixture_observation;

/**
 * @anchor fixture_preflight_c
 * Examines each change of a fixture and its inverse. It does not apply them. A check with
 * blockers is also a success. Free the check with bigip_fixture_check_free().
 * See @ref c_estate_example for a full program.
 */
const bigip_fixture_check *bigip_fixture_preflight(bigip_bytes document, char **error);

/** Frees a check and its text. NULL is safe. */
void bigip_fixture_check_free(const bigip_fixture_check *check);

/** Copies the number of blockers. Zero means that the deployment can run. */
bool bigip_fixture_blocker_count(const bigip_fixture_check *check, size_t *output);

/** Copies one blocker. */
bool bigip_fixture_blocker_at(const bigip_fixture_check *check, size_t index, bigip_fixture_blocker *output);

/**
 * @anchor fixture_rehearse_c
 * Runs a deployment in memory, and its rollback after a failure. It returns NULL if the
 * document is not valid. If the checks find a blocker, the outcome has the mode
 * BIGIP_FIXTURE_ROLLED_BACK, a failure and no writes. Free the outcome with
 * bigip_fixture_outcome_free().
 * See @ref c_estate_example for a full program.
 */
const bigip_fixture_outcome *bigip_fixture_rehearse(bigip_bytes document, char **error);

/** Frees an outcome and its text. NULL is safe. */
void bigip_fixture_outcome_free(const bigip_fixture_outcome *outcome);

/** Copies the phase, the failure and the number of records. */
bool bigip_fixture_outcome_info(const bigip_fixture_outcome *outcome, bigip_fixture_info *output);

/** Copies one write, in the order that the transaction tried them. */
bool bigip_fixture_write_at(const bigip_fixture_outcome *outcome, size_t index, bigip_fixture_receipt *output);

/** Copies the identity of one object that the rollback did not put back. */
bool bigip_fixture_pending_at(const bigip_fixture_outcome *outcome, size_t index, bigip_plan_object *output);

/** Copies the final state of one object. */
bool bigip_fixture_observation_at(const bigip_fixture_outcome *outcome, size_t index, bigip_fixture_observation *output);

/** Secrets that the agents of an estate must supply. */
typedef struct bigip_estate_secrets bigip_estate_secrets;

/** Secret that the agent of one authority must supply. */
typedef struct {
    const char *authority; /**< Authority that owns the object with the secret. */
    bigip_secret_token token; /**< Secret. */
} bigip_estate_secret;

/**
 * @anchor estate_secrets_c
 * Finds the secrets in an estate manifest in JSON. It does not connect to a device. Before a
 * deployment, call bigip_secret_agent_check() for each of them. Free the result with
 * bigip_estate_secrets_free(). See @ref c_secrets_example for a full program.
 */
const bigip_estate_secrets *bigip_estate_secrets_new(bigip_bytes manifest, char **error);

/** Frees the result and its strings. NULL is safe. */
void bigip_estate_secrets_free(const bigip_estate_secrets *secrets);

/** Returns the application of the manifest. */
const char *bigip_estate_secrets_application(const bigip_estate_secrets *secrets);

/** Copies one secret. The first index is 0. */
bool bigip_estate_secret_at(const bigip_estate_secrets *secrets, size_t index, bigip_estate_secret *output);

#ifdef __cplusplus
}
#endif
#endif
