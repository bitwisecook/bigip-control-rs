// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_ASSOCIATION_H
#define TCL_LSP_BIGIP_BINDING_ASSOCIATION_H

#include "control.h"

#ifdef __cplusplus
extern "C" {
#endif

/** @file Read-only workload associations in an estate. */

/** A workload qualified by the provider that assigns its identity. */
typedef struct {
    const char *provider;
    const char *name;
} bigip_workload_id;

/** A fully qualified object, including its authority and any parent key. */
typedef struct {
    const char *authority;
    const bigip_key *key;
} bigip_association_object;

typedef uint32_t bigip_association_lookup_kind;
enum { BIGIP_ASSOCIATION_BY_WORKLOAD = 1, BIGIP_ASSOCIATION_BY_OBJECT = 2 };

/** Exactly one selector. Zero-initialize the unused fields. */
typedef struct {
    bigip_association_lookup_kind by;
    bigip_workload_id workload;
    bigip_association_object object;
} bigip_association_lookup;

/** One relationship. A NULL ambiguity denotes a definite match. */
typedef struct {
    bigip_workload_id workload;
    bigip_association_object object;
    const char *ambiguity;
} bigip_workload_association;

/** A source and its coverage. NULL partial_reason means complete. A NULL revision is
 * allowed only for a partial source with no rows. */
typedef struct {
    const char *source;
    const char *revision;
    const char *partial_reason;
} bigip_association_evidence;

typedef struct bigip_association_answer bigip_association_answer;
typedef struct bigip_association_report bigip_association_report;

/** Runs synchronously on the calling thread. Lookup and answer are valid only until the
 * callback returns and may not be passed to another thread. Return false to fail the call.
 * An empty successful answer indicates that there is no source coverage. */
typedef struct {
    void *context;
    bool (*observe)(void *context, const bigip_association_lookup *lookup,
                    bigip_association_answer *answer);
} bigip_association_resolver;

/** Whether the answer can still accept data under the current deadline and cancellation. */
bool bigip_association_answer_active(const bigip_association_answer *answer);

/** Adds one named source and copies its fields, keys and rows during this call.
 * A failed addition invalidates the answer. Count may be zero with rows set to NULL. */
bool bigip_association_answer_add(bigip_association_answer *answer,
                                  const bigip_association_evidence *evidence,
                                  const bigip_workload_association *rows, size_t count);

/** Resolves a workload or an object with evidence scoped to this estate. The caller owns
 * the report and must free it. Lookup evidence grants no management rights. */
bigip_result bigip_estate_workload_associations(const bigip_estate *estate,
                                                const bigip_association_lookup *lookup,
                                                const bigip_association_resolver *resolver,
                                                const bigip_call *call,
                                                bigip_association_report **out, bigip_error **error);

/** Copies the original lookup view. Its strings and key are valid while the report lives. */
bool bigip_association_report_lookup(const bigip_association_report *report,
                                     bigip_association_lookup *out);

/** The number of source observations, including partial observations without rows. */
size_t bigip_association_report_count(const bigip_association_report *report);

/** Copies the source view and row count. The view borrows strings from the report. */
bool bigip_association_report_source_at(const bigip_association_report *report, size_t index,
                                        bigip_association_evidence *out, size_t *count);

/** Copies one relationship view. Its strings and key are valid while the report lives. */
bool bigip_association_report_association_at(const bigip_association_report *report,
                                             size_t source, size_t index,
                                             bigip_workload_association *out);

/** Frees the report. NULL is safe. */
void bigip_association_report_free(bigip_association_report *report);

#ifdef __cplusplus
}
#endif
#endif
