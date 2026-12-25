// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_AS3_H
#define TCL_LSP_BIGIP_BINDING_AS3_H

#include "control.h"

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Deployment of AS3 tenants, and of applications that FAST renders.
 *
 * AS3 owns the full partition of a tenant, and deletes each object that is there and not in the
 * declaration. The owner of a transaction gets that partition. A document has a token in place of
 * each secret, such as `{"secret": "probe", "version": "1"}`.
 *
 * Call bigip_transaction_compare() before the preview or the commit. A commit needs a lab record for
 * the exact versions of AS3 and of BIG-IP. Without one it fails with `bigip.qualify.capability`.
 */

/** Plans the deployment of one tenant of an AS3 declaration in JSON. No I/O. */
bigip_result bigip_device_as3_workload(const bigip_device *device, const char *declaration,
                                       const char *tenant, const char *owner, const char *request_id,
                                       bigip_transaction **transaction, bigip_error **error);
/** Plans the removal of an AS3 tenant with each object in its partition. No I/O. */
bigip_result bigip_device_as3_retirement(const bigip_device *device, const char *tenant,
                                         const char *owner, const char *request_id,
                                         bigip_transaction **transaction, bigip_error **error);

/** An application that FAST rendered. Free it with bigip_fast_application_free(). */
typedef struct bigip_fast_application bigip_fast_application;
/**
 * Renders a template of FAST on the device. `request` is JSON with `name`, such as
 * `examples/simple_tcp`, and `parameters`. FAST makes no application, and gets a marker in place of
 * each secret. The call can be NULL.
 */
bigip_result bigip_device_fast_render(const bigip_device *device, const char *request,
                                      const bigip_call *call, bigip_fast_application **application,
                                      bigip_error **error);
/** Frees an application. NULL is safe. */
void bigip_fast_application_free(bigip_fast_application *application);
/** The name of the template. The application lends the text, as for the next three functions. */
const char *bigip_fast_application_template(const bigip_fast_application *application);
/** The tenant, which is also the partition. */
const char *bigip_fast_application_tenant(const bigip_fast_application *application);
/** The name of the application in the tenant. */
const char *bigip_fast_application_name(const bigip_fast_application *application);
/** The AS3 declaration with only this application, as JSON with a token for each secret. */
const char *bigip_fast_application_declaration(const bigip_fast_application *application);
/** Plans the deployment of an application that FAST rendered. AS3 deploys it with the other
 *  applications of the tenant, as the device has them. No I/O. */
bigip_result bigip_device_fast_workload(const bigip_device *device,
                                        const bigip_fast_application *application, const char *owner,
                                        const char *request_id, bigip_transaction **transaction,
                                        bigip_error **error);
/** Plans the removal of one application of FAST. The others of the tenant stay. The last one goes
 *  with bigip_device_as3_retirement(). No I/O. */
bigip_result bigip_device_fast_retirement(const bigip_device *device, const char *tenant,
                                          const char *application, const char *owner,
                                          const char *request_id, bigip_transaction **transaction,
                                          bigip_error **error);

/**
 * Compares each AS3 tenant of the transaction with the device, and reads the baselines as
 * bigip_transaction_load() does. AS3 makes and removes objects of its own for a comparison, and a
 * protected input goes to the device. So the account needs permission to change it.
 */
bigip_result bigip_transaction_compare(bigip_transaction *transaction, const bigip_call *call,
                                       bigip_error **error);
/** One object that a request makes, changes or deletes. It has no value. */
typedef struct bigip_tenant_change {
    const char *effect;             /**< `create`, `change` or `delete`. */
    const char *kind;               /**< The kind, such as `ltm/pool`. */
    const char *path;               /**< The full path. */
    const char *const *properties;  /**< The properties that change, with their names in tmsh. */
    size_t property_count;
    bool only_secrets;              /**< Only secrets differ. AS3 encrypts a secret again for each
                                         request, so the secret can be the same one. */
} bigip_tenant_change;
/** What a comparison found for one tenant. */
typedef struct bigip_tenant_review {
    const char *tenant;
    const char *version;                 /**< The version of AS3, such as `3.56.0-10`. */
    const char *lock_key;                /**< The key of the stored declaration, or NULL. */
    const bigip_tenant_change *changes;  /**< What the request does. */
    size_t change_count;
    const bigip_tenant_change *drift;    /**< How the device differs from the last declaration before the
                                              request. */
    size_t drift_count;
} bigip_tenant_review;
/** The reviews of a transaction. They lend everything until bigip_tenant_reviews_free(). */
typedef struct bigip_tenant_reviews bigip_tenant_reviews;
/** What the last comparison found for each AS3 tenant. No I/O. */
bigip_result bigip_transaction_tenant_reviews(const bigip_transaction *transaction,
                                              bigip_tenant_reviews **reviews, bigip_error **error);
size_t bigip_tenant_reviews_count(const bigip_tenant_reviews *reviews);
/** The review of one tenant, or NULL after the last one. */
const bigip_tenant_review *bigip_tenant_reviews_at(const bigip_tenant_reviews *reviews, size_t index);
/** All the reviews as a JSON list, with the names of the structs. */
const char *bigip_tenant_reviews_json(const bigip_tenant_reviews *reviews);
void bigip_tenant_reviews_free(bigip_tenant_reviews *reviews);

/** A temporary file that an AS3 deployment made. */
typedef struct bigip_temporary_file {
    const char *path;
    const char *state;   /**< `removed` or `left`. */
    const char *reason;  /**< Why the file stays, or NULL: `was-there-before`, `other-request`,
                              `no-tenant-in-name`, `in-doubt`, `no-access` or `failed`. */
} bigip_temporary_file;
/** The files of a run. They lend everything until bigip_temporary_files_free(). */
typedef struct bigip_temporary_files bigip_temporary_files;
/** The temporary files that the AS3 deployment of a run made. The list is empty while the run has no
 *  result. It reads only the journal. */
bigip_result bigip_run_temporary_files(const bigip_run *run, const bigip_call *call,
                                       bigip_temporary_files **files, bigip_error **error);
size_t bigip_temporary_files_count(const bigip_temporary_files *files);
/** One file, or NULL after the last one. */
const bigip_temporary_file *bigip_temporary_files_at(const bigip_temporary_files *files, size_t index);
/** All the files as a JSON list, with the names of the struct. */
const char *bigip_temporary_files_json(const bigip_temporary_files *files);
void bigip_temporary_files_free(bigip_temporary_files *files);

#ifdef __cplusplus
}
#endif
#endif
