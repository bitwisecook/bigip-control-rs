// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include <c/bigip.h>

#undef NDEBUG
#include <assert.h>
#include <pthread.h>
#include <string.h>

enum behavior { NORMAL, FOREIGN, WRONG_PARENT, NO_REVISION, DUPLICATE_SOURCE,
                BAD_ENTRY, ABANDON, CANCEL, EMPTY };

struct context {
    pthread_t caller;
    bigip_call *call;
    const bigip_key *member;
    const bigip_key *other_member;
    enum behavior behavior;
    unsigned invocations;
};

static bool resolve(void *opaque, const bigip_association_lookup *lookup,
                    bigip_association_answer *answer) {
    struct context *ctx = opaque;
    assert(pthread_equal(ctx->caller, pthread_self()));
    assert(bigip_association_answer_active(answer));
    ++ctx->invocations;
    if (ctx->behavior == EMPTY) return true;
    if (ctx->behavior == CANCEL) {
        bigip_call_cancel(ctx->call);
        assert(!bigip_association_answer_active(answer));
    }

    char revision[] = "rev-2";
    const bigip_association_evidence source = {
        "registry", ctx->behavior == NO_REVISION ? NULL : revision, NULL,
    };
    const bigip_association_evidence partial = {"labels", NULL, "inventory unavailable"};
    bigip_workload_association rows[] = {
        {{"registry", "checkout"}, {"east", ctx->member}, NULL},
        {{"registry", "checkout"}, {"west", ctx->member}, "same name in two sites"},
    };
    if (lookup->by == BIGIP_ASSOCIATION_BY_OBJECT) {
        assert(strcmp(lookup->object.authority, "west") == 0);
        const bigip_key *parent = bigip_key_parent(lookup->object.key);
        assert(parent && strcmp(bigip_key_name(parent), "/P/pool") == 0);
        rows[0].object = lookup->object;
        rows[1].object = lookup->object;
        rows[1].workload.name = "billing";
        rows[1].ambiguity = NULL;
    } else {
        assert(lookup->by == BIGIP_ASSOCIATION_BY_WORKLOAD);
        assert(!lookup->object.key && !lookup->object.authority);
        assert(strcmp(lookup->workload.provider, "registry") == 0);
        assert(strcmp(lookup->workload.name, "checkout") == 0);
    }
    if (ctx->behavior == FOREIGN) rows[1].object.authority = "outside";
    if (ctx->behavior == WRONG_PARENT) rows[1].object.key = ctx->other_member;
    if (ctx->behavior == BAD_ENTRY) {
        const bigip_workload_association invalid = {{"registry", "checkout"}, {"east", NULL}, NULL};
        assert(!bigip_association_answer_add(answer, &source, &invalid, 1));
        assert(!bigip_association_answer_active(answer));
        assert(!bigip_association_answer_add(answer, &source, rows, 2));
        return true;
    }
    if (ctx->behavior == CANCEL) {
        assert(!bigip_association_answer_add(answer, &source, rows, 2));
        return true;
    }
    assert(bigip_association_answer_add(answer, &source, rows, 2));
    assert(bigip_association_answer_add(answer, &partial, NULL, 0));
    if (ctx->behavior == DUPLICATE_SOURCE)
        assert(bigip_association_answer_add(answer, &source, NULL, 0));
    revision[0] = 'x';
    return ctx->behavior != ABANDON;
}

static void rejected(const bigip_estate *estate, const bigip_association_lookup *lookup,
                     const bigip_association_resolver *resolver, const bigip_call *call,
                     const char *code) {
    bigip_error *error = NULL;
    bigip_association_report *report = NULL;
    assert(bigip_estate_workload_associations(estate, lookup, resolver, call, &report, &error)
           == BIGIP_FAILED);
    assert(report == NULL && error != NULL);
    if (code) assert(strcmp(bigip_error_code(error), code) == 0);
    bigip_error_free(error);
}

int main(void) {
    const bigip_fixture_member seed[] = {{"/P/m:443", 1}};
    bigip_fixture_device *fixture = NULL;
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    bigip_drivers *drivers = bigip_drivers_new();
    bigip_adaptor *adaptor = NULL;
    bigip_estate *estate = NULL;
    bigip_key *pool = NULL;
    bigip_key *member = NULL;
    assert(bigip_fixture_device_pool("/P/pool", seed, 1, &fixture, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_connection_fixture(fixture, &connection, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_rest(connection, &driver, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_drivers_add(drivers, "east", driver, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_drivers_add(drivers, "west", driver, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_adaptor_open(drivers, NULL, NULL, &adaptor, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_estate_open(adaptor, NULL, 0, &estate, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_key_new("ltm/pool", "/P/pool", &pool, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_key_part(pool, "ltm/pool/members", "/P/m:443", &member, NULL) == BIGIP_SUCCEEDED);

    bigip_key *other_pool = NULL;
    bigip_key *other_member = NULL;
    assert(bigip_key_new("ltm/pool", "/P/other", &other_pool, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_key_part(other_pool, "ltm/pool/members", "/P/m:443", &other_member, NULL)
           == BIGIP_SUCCEEDED);
    struct context ctx = {.caller = pthread_self(), .member = member, .other_member = other_member};
    const bigip_association_resolver resolver = {&ctx, resolve};
    const bigip_association_lookup by_workload = {
        .by = BIGIP_ASSOCIATION_BY_WORKLOAD, .workload = {"registry", "checkout"},
    };
    const bigip_association_lookup by_object = {
        .by = BIGIP_ASSOCIATION_BY_OBJECT, .object = {"west", member},
    };
    const bigip_association_lookup unknown_object = {
        .by = BIGIP_ASSOCIATION_BY_OBJECT, .object = {"outside", member},
    };
    bigip_association_report *report = NULL;
    assert(bigip_estate_workload_associations(estate, &by_workload, &resolver, NULL, &report, NULL)
           == BIGIP_SUCCEEDED);
    assert(ctx.invocations == 1 && bigip_association_report_count(report) == 2);
    bigip_association_evidence source;
    size_t rows = 0;
    assert(bigip_association_report_source_at(report, 0, &source, &rows));
    assert(rows == 2 && strcmp(source.source, "registry") == 0);
    assert(strcmp(source.revision, "rev-2") == 0 && !source.partial_reason);
    assert(bigip_association_report_source_at(report, 1, &source, &rows));
    assert(rows == 0 && !source.revision && strcmp(source.partial_reason, "inventory unavailable") == 0);
    assert(!bigip_association_report_source_at(report, 2, &source, &rows));
    bigip_workload_association row;
    assert(bigip_association_report_association_at(report, 0, 0, &row));
    assert(strcmp(row.object.authority, "east") == 0 && !row.ambiguity);
    assert(bigip_association_report_association_at(report, 0, 1, &row));
    assert(strcmp(row.object.authority, "west") == 0 && row.ambiguity);
    assert(strcmp(bigip_key_name(bigip_key_parent(row.object.key)), "/P/pool") == 0);
    assert(!bigip_association_report_association_at(report, 0, 2, &row));
    bigip_association_report_free(report);

    assert(bigip_estate_workload_associations(estate, &by_object, &resolver, NULL, &report, NULL)
           == BIGIP_SUCCEEDED);
    assert(ctx.invocations == 2 && bigip_association_report_association_at(report, 0, 1, &row));
    bigip_association_lookup original;
    assert(bigip_association_report_lookup(report, &original) && original.by == BIGIP_ASSOCIATION_BY_OBJECT);
    assert(strcmp(original.object.authority, "west") == 0);
    assert(strcmp(bigip_key_name(bigip_key_parent(original.object.key)), "/P/pool") == 0);
    assert(strcmp(row.workload.name, "billing") == 0 && !row.ambiguity);
    bigip_association_report_free(report);

    ctx.behavior = EMPTY;
    assert(bigip_estate_workload_associations(estate, &by_workload, &resolver, NULL, &report, NULL)
           == BIGIP_SUCCEEDED);
    assert(bigip_association_report_count(report) == 0);
    bigip_association_report_free(report);
    rejected(estate, &unknown_object, &resolver, NULL, NULL);
    assert(ctx.invocations == 3);

    ctx.behavior = FOREIGN;
    rejected(estate, &by_workload, &resolver, NULL, NULL);
    ctx.behavior = WRONG_PARENT;
    rejected(estate, &by_object, &resolver, NULL, "bigip.observation.invalid");
    ctx.behavior = NO_REVISION;
    rejected(estate, &by_workload, &resolver, NULL, "bigip.observation.invalid");
    ctx.behavior = DUPLICATE_SOURCE;
    rejected(estate, &by_workload, &resolver, NULL, "bigip.observation.invalid");
    ctx.behavior = BAD_ENTRY;
    rejected(estate, &by_workload, &resolver, NULL, "bigip.c.argument");
    ctx.behavior = ABANDON;
    rejected(estate, &by_workload, &resolver, NULL, "bigip.observation.invalid");
    ctx.behavior = CANCEL;
    ctx.call = bigip_call_new(0);
    assert(ctx.call);
    rejected(estate, &by_workload, &resolver, ctx.call, "bigip.wait.cancelled");
    assert(ctx.invocations == 10);
    rejected(estate, &by_workload, &resolver, ctx.call, "bigip.wait.cancelled");
    assert(ctx.invocations == 10);

    bigip_device *device = NULL;
    bigip_claims *claims = NULL;
    const bigip_key *keys[] = {pool};
    assert(bigip_adaptor_device(adaptor, "east", &device, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_device_claims(device, keys, 1, &claims, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_claims_count(claims) == 1 && bigip_claims_at(claims, 0) == NULL);
    assert(bigip_fixture_device_writes(fixture) == 0);
    bigip_claims_free(claims);
    bigip_device_free(device);
    bigip_call_free(ctx.call);
    bigip_key_free(other_member);
    bigip_key_free(other_pool);
    bigip_key_free(member);
    bigip_key_free(pool);
    bigip_estate_free(estate);
    bigip_adaptor_free(adaptor);
    bigip_drivers_free(drivers);
    bigip_driver_free(driver);
    bigip_connection_free(connection);
    bigip_fixture_device_free(fixture);
}
