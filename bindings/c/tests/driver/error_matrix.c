// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fails one exchange of the program in each way, for bindings/tests/test_error_matrix.py.

#include "../../bigip.h"

#undef NDEBUG
#include <assert.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char POOL[] = "/P/checkout";
static const char WEB1[] = "/P/web1:8443";

typedef struct {
    const bigip_fixture_device *lab;
    const char *method, *path; /* The request that fails. */
    bool apply;
    uint16_t status;
    const char *body;
    atomic_int sends;
} faulty;

static bool send_request(void *context, const bigip_rest_message *request,
                         bigip_rest_answer *answer) {
    faulty *self = context;
    if (strcmp(request->method, self->method) != 0 || strstr(request->target, self->path) == NULL) {
        return bigip_fixture_device_answer(self->lab, request, answer);
    }
    ++self->sends;
    if (self->apply) {
        const bigip_rest_response *reply = NULL;
        assert(bigip_fixture_device_exchange(self->lab, request, &reply, NULL) == BIGIP_SUCCEEDED);
        bigip_rest_response_free(reply);
    }
    return self->status != 0 && bigip_rest_answer_set_status(answer, self->status) &&
           bigip_rest_answer_add_header(answer, "Content-Type", "application/json") &&
           bigip_rest_answer_add_body(answer, self->body, strlen(self->body));
}

static void print_error(const char *field, bigip_error *error) {
    assert(error != NULL);
    printf("\t%s=%s,%s,%s,%s,%s,%s", field, bigip_error_kind(error), bigip_error_class(error),
           bigip_error_code(error), bigip_error_delivery(error), bigip_error_retry(error),
           bigip_error_retryable(error) ? "true" : "false");
    bigip_error_free(error);
}

static void print_outcome(const char *field, bigip_outcome *outcome, bigip_error *error) {
    if (outcome == NULL) {
        print_error(field, error);
        return;
    }
    printf("\t%s=%s", field, bigip_outcome_committed(outcome) ? "committed" : "unchanged");
    bigip_outcome_free(outcome);
}

/* Prints the state of a run. True if it is in doubt. */
static bool print_state(const char *field, const bigip_run *run) {
    bigip_run_status *status = NULL;
    assert(bigip_run_status_of(run, NULL, &status, NULL) == BIGIP_SUCCEEDED);
    printf("\t%s=%s", field, bigip_run_status_state(status));
    const bool in_doubt = strcmp(bigip_run_status_state(status), "in-doubt") == 0;
    bigip_run_status_free(status);
    return in_doubt;
}

static void write_case(const bigip_adaptor *adaptor, const bigip_device *device,
                       const bigip_key *pool, const bigip_fixture_device *lab) {
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    const char *path[] = {"members", WEB1, "ratio"};
    const bigip_data five = {.type = BIGIP_DATA_INTEGER, .integer = 5};
    assert(bigip_transaction_set(tx, pool, path, 3, &five, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_outcome *outcome = NULL;
    bigip_error *error = NULL;
    bigip_transaction_commit(tx, NULL, &outcome, &error);
    print_outcome("result", outcome, error);
    int64_t ratio = 0;
    assert(bigip_fixture_device_ratio(lab, POOL, WEB1, &ratio));
    printf("\tapplied=%s", ratio == 5 ? "true" : "false");
    bigip_run *run = NULL;
    assert(bigip_transaction_run(tx, &run));
    if (print_state("state", run)) {
        bigip_run_statuses *statuses = NULL;
        assert(bigip_adaptor_recover(adaptor, NULL, &statuses, NULL) == BIGIP_SUCCEEDED);
        bigip_run_statuses_free(statuses);
        bigip_run *later = NULL;
        assert(bigip_adaptor_run(adaptor, bigip_run_id(run), NULL, &later, NULL) ==
               BIGIP_SUCCEEDED);
        outcome = NULL;
        error = NULL;
        bigip_run_outcome(later, NULL, &outcome, &error);
        print_outcome("recovered", outcome, error);
        print_state("recovered_state", later);
        bigip_run_free(later);
    }
    bigip_run_free(run);
    bigip_transaction_free(tx);
}

static void read_case(const bigip_device *device, const bigip_key *pool) {
    const bigip_load_options options = {.keys = &pool, .key_count = 1};
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    if (bigip_device_load(device, &options, &view, &error) != BIGIP_SUCCEEDED) {
        print_error("result", error);
        return;
    }
    const int32_t presence = bigip_observation_presence(bigip_view_get(view, pool));
    printf("\tresult=%s", presence > 0 ? "present" : presence == 0 ? "absent" : "unknown");
    bigip_view_free(view);
}

/* The next field of a line with tabs. The last one can be empty. */
static char *field(char **line) {
    char *start = *line, *end = start + strcspn(start, "\t\n");
    *line = *end == '\0' ? end : end + 1;
    *end = '\0';
    return start;
}

int main(void) {
    char line[1024];
    while (fgets(line, sizeof line, stdin) != NULL) {
        char *rest = line;
        const char *name = field(&rest);
        const bool reads = strncmp(name, "rest-read/", 10) == 0;
        const bigip_fixture_member members[] = {{WEB1, 2}};
        bigip_fixture_device *lab = NULL;
        assert(bigip_fixture_device_pool(POOL, members, 1, &lab, NULL) == BIGIP_SUCCEEDED);
        faulty exchange = {.lab = lab,
                           .method = reads ? "GET" : "PATCH",
                           .path = reads ? "/mgmt/tm/ltm/pool" : "/mgmt/tm/transaction/"};
        exchange.apply = strcmp(field(&rest), "apply") == 0;
        exchange.status = (uint16_t)strtoul(field(&rest), NULL, 10);
        exchange.body = field(&rest);

        const bigip_exchange *native = bigip_exchange_new(send_request, &exchange, NULL, NULL);
        bigip_connection *connection = NULL;
        assert(bigip_connection_exchange(native, &connection, NULL) == BIGIP_SUCCEEDED);
        bigip_driver *driver = NULL;
        assert(bigip_driver_rest(connection, &driver, NULL) == BIGIP_SUCCEEDED);
        bigip_drivers *drivers = bigip_drivers_new();
        assert(bigip_drivers_add(drivers, "east-a", driver, NULL) == BIGIP_SUCCEEDED);
        bigip_adaptor *adaptor = NULL;
        assert(bigip_adaptor_open(drivers, NULL, NULL, &adaptor, NULL) == BIGIP_SUCCEEDED);
        bigip_device *device = NULL;
        assert(bigip_adaptor_device(adaptor, "east-a", &device, NULL) == BIGIP_SUCCEEDED);
        bigip_key *pool = NULL;
        assert(bigip_device_key(device, "ltm/pool", POOL, &pool, NULL) == BIGIP_SUCCEEDED);

        fputs(name, stdout);
        if (reads)
            read_case(device, pool);
        else
            write_case(adaptor, device, pool, lab);
        printf("\tsends=%d\n", exchange.sends);

        bigip_key_free(pool);
        bigip_device_free(device);
        bigip_adaptor_free(adaptor);
        bigip_drivers_free(drivers);
        bigip_driver_free(driver);
        bigip_connection_free(connection);
        bigip_exchange_free(native);
        bigip_fixture_device_free(lab);
    }
    return 0;
}
