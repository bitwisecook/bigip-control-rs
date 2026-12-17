// SPDX-License-Identifier: MIT

#include "../../bigip.h"

#undef NDEBUG
#include <assert.h>
#include <string.h>

#define POOL(properties) (bigip_declared_resource){"tm:ltm:pool", "{\"name\": \"web\"" properties "}", NULL}

static bool is(bigip_bytes text, const char *expected) {
    return text.length == strlen(expected) && memcmp(text.data, expected, text.length) == 0;
}

static void refuses(bigip_declared_resource resource, bigip_declaration_reason reason, const char *name,
                    const char *value) {
    const bigip_declaration desired = {"/Common/shop", &resource, 1, NULL};
    const bigip_declared_failure *failure = NULL;
    char *error = NULL;
    assert(!bigip_declared_plan_new(NULL, &desired, &error, &failure));
    assert(error);
    bigip_declared_failure_view view;
    assert(bigip_declared_failure_info(failure, &view) && view.reason == reason && view.outcome == 0);
    bigip_declared_field field;
    bool found = false;
    for (size_t i = 0; bigip_declared_failure_field(failure, i, &field); ++i) {
        found = found || (is(field.name, name) && is(field.value, value));
    }
    assert(found);
    bigip_declared_failure_free(failure);
    bigip_parse_error_free(error);
}

static void fails(const bigip_declared_plan *plan, const bigip_declaration *current, bigip_declared_fault fault,
                  bigip_read_status expected, bigip_declared_outcome outcome, bigip_declared_delivery delivery) {
    const bigip_declared_failure *failure = NULL;
    char *error = NULL;
    bigip_read_status status;
    assert(!bigip_declared_rehearse(plan, current, fault, &status, &error, &failure));
    assert(error && status == expected);
    bigip_declared_failure_view view;
    assert(bigip_declared_failure_info(failure, &view) && view.reason == 0);
    assert(view.outcome == outcome && view.delivery == delivery && is(view.application, "/Common/shop"));
    bigip_declared_blocker blocker;
    assert(bigip_declared_failure_blocker(failure, 0, &blocker) == (outcome == BIGIP_DECLARED_BLOCKED));
    if (outcome == BIGIP_DECLARED_BLOCKED) assert(blocker.reason == BIGIP_DECLARED_ABSENT);
    const bigip_declared_read *observed = bigip_declared_failure_observed(failure);
    assert((observed != NULL) == (outcome == BIGIP_DECLARED_UNCERTAIN));
    bigip_declared_read_view read;
    if (observed) assert(bigip_declared_read_info(observed, &read) && read.exists && read.resource_count == 2);
    bigip_declared_failure_free(failure);
    bigip_parse_error_free(error);
}

int main(void) {
    const bigip_declared_resource before = POOL(", \"description\": \"before\""), after = POOL(", \"description\": \"after\"");
    const bigip_declaration previous = {"/Common/shop", &before, 1, NULL}, desired = {"/Common/shop", &after, 1, NULL};
    const bigip_declaration empty = {"/Common/shop", NULL, 0, NULL}, other = {"/Common/other", &before, 1, NULL};

    const bigip_declared_plan *plan = bigip_declared_plan_new(&previous, &desired, NULL, NULL);
    const bigip_declared_result *applied =
        bigip_declared_rehearse(plan, NULL, BIGIP_DECLARED_NO_FAULT, NULL, NULL, NULL);
    bigip_declared_result_view result;
    assert(bigip_declared_result_info(applied, &result) && result.action == BIGIP_DECLARED_REPLACE);
    bigip_declared_comparison_view counts;
    assert(bigip_declared_comparison_counts(bigip_declared_result_comparison(applied), &counts));
    assert(counts.missing + counts.unexpected + counts.unconfirmed == 0 && !counts.incomplete);
    bigip_declared_result_free(applied);

    fails(plan, &other, BIGIP_DECLARED_NO_FAULT, BIGIP_READ_BLOCKED, BIGIP_DECLARED_BLOCKED, BIGIP_DELIVERY_NOT_SENT);
    fails(plan, NULL, BIGIP_DECLARED_REFUSE, BIGIP_READ_DRIVER_ERROR, BIGIP_DECLARED_REFUSED, BIGIP_DELIVERY_ANSWERED);
    fails(plan, NULL, BIGIP_DECLARED_LOSE_RESPONSE, BIGIP_READ_DRIVER_ERROR, BIGIP_DECLARED_UNCERTAIN,
          BIGIP_DELIVERY_MAYBE_DELIVERED);
    bigip_declared_plan_free(plan);

    plan = bigip_declared_plan_new(&previous, &empty, NULL, NULL);
    assert(plan);
    bigip_declared_plan_free(plan);
    plan = bigip_declared_plan_new(&empty, NULL, NULL, NULL);
    assert(plan && !bigip_declared_plan_inverse(plan));
    bigip_declared_plan_free(plan);

    refuses(POOL(", \"generation\": 4"), BIGIP_DECLARATION_READ_ONLY, "property", "generation");
    refuses((bigip_declared_resource){"pool", "{\"name\": \"web\"}", NULL}, BIGIP_DECLARATION_KIND, "kind", "pool");
    refuses((bigip_declared_resource){"tm:ltm:pool", "{\"name\": \"web\"}", "{\"kind\": \"other\"}"},
            BIGIP_DECLARATION_SETTING, "field", "kind");
    const bigip_declared_resource rule = {"tm:ltm:rule", "{\"name\": \"r\"}", "{\"fromData\": {\"text\": \"x\"}}"};
    const bigip_declaration loaded = {"/Common/shop", &rule, 1, NULL};
    const bigip_declared_plan *load = bigip_declared_plan_new(NULL, &loaded, NULL, NULL);
    assert(load);
    bigip_declared_plan_free(load);
    const bigip_declared_failure *failure = NULL;
    const bigip_declaration text = {"/Common/shop", &(bigip_declared_resource){"tm:ltm:pool", "text", NULL}, 1, NULL};
    assert(!bigip_declared_plan_new(NULL, &text, NULL, &failure) && !failure);

    const char saved[] = "{\"name\": \"/Common/shop\", \"partition\": \"Common\", \"resources\": [{\"kind\": \"tm:ltm:pool\","
                         " \"properties\": {\"fullPath\": \"/Common/shop/web\", \"description\": \"other\"}}]}";
    const bigip_bytes response = {(const uint8_t *)saved, sizeof saved - 1};
    const bigip_declared_compared *compared = bigip_declared_compare(&desired, response, NULL, NULL);
    bigip_declared_object object;
    assert(bigip_declared_read_resource(bigip_declared_compared_application(compared), 0, &object));
    assert(is(object.path, "/Common/shop/web"));
    bigip_declared_unconfirmed row;
    assert(bigip_declared_comparison_unconfirmed(bigip_declared_compared_comparison(compared), 0, &row));
    assert(row.doubt == BIGIP_DECLARED_DIFFERENT);
    bigip_declared_compared_free(compared);
    assert(!bigip_declared_compare(&other, response, NULL, NULL));
    return 0;
}
