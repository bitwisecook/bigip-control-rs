// SPDX-License-Identifier: MIT

// Load, preview, commit and revert one pool-member change on an in-memory fixture.

#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void require(bool accepted, const char *label, bigip_error **problem) {
    if (accepted) return;
    if (problem && *problem) {
        fprintf(stderr, "%s: %s\n", label, bigip_error_code(*problem));
        bigip_error_free(*problem);
    } else {
        fprintf(stderr, "%s\n", label);
    }
    exit(EXIT_FAILURE);
}

static void check(bigip_result result, const char *label, bigip_error **problem) {
    require(result == BIGIP_SUCCEEDED, label, problem);
}

static int64_t ratio(bigip_fixture_device *fixture, const char *pool, const char *member) {
    int64_t value = 0;
    require(bigip_fixture_device_ratio(fixture, pool, member, &value), "fixture member", NULL);
    return value;
}

int main(void) {
    const char *pool_name = "/P/checkout";
    const char *first = "/P/web1:8443";
    const char *second = "/P/web2:8443";
    const bigip_fixture_member members[] = {{first, 2}, {second, 1}};
    bigip_fixture_device *fixture = NULL;
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    bigip_adaptor *adaptor = NULL;
    bigip_device *device = NULL;
    bigip_key *pool = NULL;
    bigip_transaction *tx = NULL;
    bigip_preview *preview = NULL;
    bigip_outcome *outcome = NULL;
    bigip_outcome *inverse = NULL;
    bigip_run *run = NULL;
    bigip_run *before = NULL;
    bigip_run_status *status = NULL;
    bigip_error *error = NULL;

    check(bigip_fixture_device_pool(pool_name, members, 2, &fixture, &error), "fixture", &error);
    check(bigip_connection_fixture(fixture, &connection, &error), "connection", &error);
    check(bigip_driver_rest(connection, &driver, &error), "driver", &error);
    // [open-adaptor]
    bigip_drivers *drivers = bigip_drivers_new();
    require(drivers, "driver list", NULL);
    check(bigip_drivers_add(drivers, "east-a", driver, &error), "authority", &error);
    check(bigip_adaptor_open(drivers, NULL, NULL, &adaptor, &error), "adaptor", &error);
    bigip_drivers_free(drivers);
    bigip_driver_free(driver);
    bigip_connection_free(connection);
    check(bigip_adaptor_device(adaptor, "east-a", &device, &error), "device", &error);
    // [open-adaptor]
    check(bigip_device_key(device, "ltm/pool", pool_name, &pool, &error), "pool", &error);

    const char *path[] = {"members", first, "ratio"};
    const bigip_data desired = {.type = BIGIP_DATA_INTEGER, .integer = 5};
    check(bigip_device_transaction(device, "checkout-member-ratio", &tx, &error), "transaction", &error);
    check(bigip_transaction_set(tx, pool, path, 3, &desired, &error), "draft ratio", &error);
    // [preview-transaction]
    check(bigip_transaction_load(tx, NULL, &error), "load baseline", &error);
    check(bigip_transaction_preview(tx, &preview, &error), "preview", &error);
    require(bigip_preview_ready(preview) && bigip_preview_change_count(preview) == 1, "one ready change", NULL);
    // [preview-transaction]
    require(ratio(fixture, pool_name, first) == 2 && !bigip_transaction_run(tx, &before),
          "no admission or effect from preview", NULL);
    puts("preview: ratio 2 -> 5");

    check(bigip_transaction_commit(tx, NULL, &outcome, &error), "commit", &error);
    require(bigip_outcome_committed(outcome) && ratio(fixture, pool_name, first) == 5,
          "committed ratio", NULL);
    require(bigip_transaction_run(tx, &run), "admitted run", NULL);
    check(bigip_run_status_of(run, NULL, &status, &error), "journal status", &error);
    require(strcmp(bigip_run_status_state(status), "committed") == 0, "committed run", NULL);
    puts("commit: ratio 5, run committed");

    check(bigip_outcome_revert(outcome, NULL, &inverse, &error), "revert", &error);
    require(bigip_outcome_committed(inverse) && ratio(fixture, pool_name, first) == 2 &&
          ratio(fixture, pool_name, second) == 1, "restored ratio and unchanged neighbour", NULL);
    puts("revert: ratio 2, neighbour ratio 1");

    bigip_outcome_free(inverse);
    bigip_run_status_free(status);
    bigip_run_free(run);
    bigip_outcome_free(outcome);
    bigip_preview_free(preview);
    bigip_transaction_free(tx);
    bigip_key_free(pool);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(fixture);
    return EXIT_SUCCESS;
}
