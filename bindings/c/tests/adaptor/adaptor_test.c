// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The front door in C: an adaptor, a device, a load, and a transaction with its run and outcome,
// over the fixture device.

#define _POSIX_C_SOURCE 200809L

#include "../../bigip.h"

#undef NDEBUG
#include <assert.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <pthread.h>
#include <time.h>
#include "../../../tests/encrypted_ucs_fixture.h"

static const char POOL[] = "/P/checkout";
static const char WEB1[] = "/P/web1:8443";
static const char WEB2[] = "/P/web2:8443";

static bigip_fixture_device *fixture(void) {
    const bigip_fixture_member members[] = {{WEB1, 2}, {WEB2, 1}};
    bigip_fixture_device *device = NULL;
    bigip_error *error = NULL;
    assert(bigip_fixture_device_pool(POOL, members, 2, &device, &error) == BIGIP_SUCCEEDED);
    assert(error == NULL && device != NULL);
    return device;
}

static int64_t ratio(const bigip_fixture_device *device, const char *member) {
    int64_t value = -1;
    assert(bigip_fixture_device_ratio(device, POOL, member, &value));
    return value;
}

typedef bigip_result (*make_driver)(const bigip_connection *, bigip_driver **, bigip_error **);

/* Adds a driver over the connection for an authority, and frees the connection. */
static void add_driver(bigip_drivers *drivers, const char *authority, bigip_connection *connection,
                       make_driver make) {
    bigip_driver *driver = NULL;
    assert(make(connection, &driver, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_drivers_add(drivers, authority, driver, NULL) == BIGIP_SUCCEEDED);
    bigip_driver_free(driver);
    bigip_connection_free(connection);
}

static bigip_connection *fixture_connection(const bigip_fixture_device *device) {
    bigip_connection *connection = NULL;
    assert(bigip_connection_fixture(device, &connection, NULL) == BIGIP_SUCCEEDED);
    return connection;
}

static bigip_connection *driver_connection(const bigip_exchange *driver) {
    bigip_connection *connection = NULL;
    assert(bigip_connection_exchange(driver, &connection, NULL) == BIGIP_SUCCEEDED);
    return connection;
}

static bigip_adaptor *open_drivers(bigip_drivers *drivers, const bigip_providers *providers) {
    bigip_adaptor *adaptor = NULL;
    bigip_error *error = NULL;
    assert(bigip_adaptor_open(drivers, providers, NULL, &adaptor, &error) == BIGIP_SUCCEEDED);
    bigip_drivers_free(drivers);
    return adaptor;
}

static bigip_adaptor *open_fixture(const bigip_fixture_device *device) {
    bigip_drivers *drivers = bigip_drivers_new();
    add_driver(drivers, "east-a", fixture_connection(device), bigip_driver_rest);
    return open_drivers(drivers, NULL);
}

/* The rest driver of the program, for an authority. */
static bigip_adaptor *open_driver(const bigip_exchange *driver, const bigip_providers *providers) {
    bigip_drivers *drivers = bigip_drivers_new();
    add_driver(drivers, "east-a", driver_connection(driver), bigip_driver_rest);
    return open_drivers(drivers, providers);
}

static bigip_device *device_of(const bigip_adaptor *adaptor) {
    bigip_device *device = NULL;
    assert(bigip_adaptor_device(adaptor, "east-a", &device, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_device_authority(device), "east-a") == 0);
    return device;
}

static bigip_key *key_of(const bigip_device *device, const char *kind, const char *path) {
    bigip_key *key = NULL;
    assert(bigip_device_key(device, kind, path, &key, NULL) == BIGIP_SUCCEEDED);
    return key;
}

static void set_ratio(bigip_transaction *tx, const bigip_key *pool, const char *member, int64_t value) {
    const char *path[] = {"members", member, "ratio"};
    bigip_data data = {.type = BIGIP_DATA_INTEGER, .integer = value};
    assert(bigip_transaction_set(tx, pool, path, 3, &data, NULL) == BIGIP_SUCCEEDED);
}

static void expect_code(bigip_error *error, const char *code) {
    assert(error != NULL);
    if (strcmp(bigip_error_code(error), code) != 0) {
        fprintf(stderr, "expected %s, got %s: %s\n", code, bigip_error_code(error), bigip_error_message(error));
        assert(0);
    }
    bigip_error_free(error);
}

static void a_load_gives_a_typed_view(void) {
    bigip_fixture_device *lab = fixture();
    bigip_adaptor *adaptor = open_fixture(lab);
    bigip_device *device = device_of(adaptor);
    bigip_key *pool = key_of(device, "ltm/pool", POOL);
    assert(strcmp(bigip_key_kind(pool), "ltm/pool") == 0 && strcmp(bigip_key_name(pool), POOL) == 0);

    const bigip_key *keys[] = {pool};
    bigip_load_options options = {.keys = keys, .key_count = 1};
    bigip_view *view = NULL;
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_view_count(view) == 1);
    const bigip_observation *observed = bigip_view_get(view, pool);
    assert(observed != NULL && bigip_observation_presence(observed) == 1);
    assert(strcmp(bigip_observation_source(observed), "rest") == 0);
    const bigip_field *mode = bigip_observation_field(observed, "load-balancing-mode");
    assert(mode != NULL && mode->state == BIGIP_FIELD_KNOWN && mode->value.type == BIGIP_DATA_TEXT);
    assert(bigip_observation_part_count(observed) == 2);
    const bigip_observation *web1 = bigip_observation_part_at(observed, 0);
    const bigip_field *web1_ratio = bigip_observation_field(web1, "ratio");
    assert(web1_ratio->value.type == BIGIP_DATA_INTEGER && web1_ratio->value.integer == 2);
    const bigip_field *members = bigip_observation_field(observed, "members");
    assert(members->value.type == BIGIP_DATA_LIST && members->value.count == 2);
    assert(strcmp(members->value.items[0].text, WEB1) == 0);
    char *json = NULL;
    assert(bigip_view_json(view, &json, NULL) == BIGIP_SUCCEEDED && strstr(json, POOL) != NULL);
    bigip_text_free(json);
    json = NULL;
    assert(bigip_view_json(NULL, &json, NULL) == BIGIP_FAILED && json == NULL);

    bigip_load_options nothing = {0};
    bigip_view *none = NULL;
    bigip_error *error = NULL;
    assert(bigip_device_load(device, &nothing, &none, &error) == BIGIP_FAILED && none == NULL);
    assert(strcmp(bigip_error_class(error), "invalid") == 0);
    expect_code(error, "bigip.c.argument");
    bigip_key *unknown = NULL;
    assert(bigip_device_key(device, "ltm/no-such-kind", "/P/x", &unknown, &error) == BIGIP_FAILED);
    bigip_error_free(error);
    // The load read one pool, so an empty list of virtual servers would mislead.
    assert(bigip_view_check_kind(view, "ltm/pool", NULL) == BIGIP_SUCCEEDED);
    assert(bigip_view_check_kind(view, "ltm/virtual", &error) == BIGIP_FAILED);
    expect_code(error, "bigip.view.not-loaded");

    bigip_view_free(view);
    bigip_key_free(pool);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(lab);
}

static void the_state_of_a_device_is_a_struct(void) {
    bigip_first_contact *contact = NULL;
    assert(bigip_first_contact_parse("{\"state\":\"expired\",\"http_status\":401}", &contact, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(contact->state, "expired") == 0 && contact->http_status == 401);
    bigip_first_contact_free(contact);

    bigip_baseline_readiness *ready = NULL;
    assert(bigip_baseline_readiness_parse("{\"mcp_phase\":null,\"config\":true,\"license\":false,"
        "\"provision\":null,\"configuration_ready\":false}", &ready, NULL) == BIGIP_SUCCEEDED);
    assert(ready->mcp_phase == NULL && ready->has_config && ready->config && ready->has_license && !ready->license);
    assert(!ready->has_provision && !ready->configuration_ready);
    bigip_baseline_readiness_free(ready);

    bigip_license_status *licence = NULL;
    assert(bigip_license_status_parse("{\"licensed_version\":\"21.1.0\",\"platform_id\":null,"
        "\"license_end_date\":null,\"service_check_date\":null}", &licence, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(licence->licensed_version, "21.1.0") == 0 && licence->platform_id == NULL);
    bigip_license_status_free(licence);

    bigip_run_closure *closure = NULL;
    assert(bigip_run_closure_parse("{\"actor\":\"dana\",\"reason\":\"seen\",\"at\":1700000000,\"digest\":\"d1\"}",
                                   &closure, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(closure->actor, "dana") == 0 && closure->at == 1700000000);
    bigip_run_closure_free(closure);

    bigip_error *error = NULL;
    assert(bigip_license_status_parse("{\"registration\":\"hidden\"}", &licence, &error) == BIGIP_FAILED);
    assert(strstr(bigip_error_message(error), "hidden") == NULL);
    expect_code(error, "bigip.c.argument");
    assert(bigip_first_contact_parse("{\"state\":\"active\",\"http_status\":70000}", &contact, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.c.argument");
}

static void network_lists_go_to_json_and_come_back(void) {
    const char *const servers[] = {"192.0.2.1", "192.0.2.2"};
    bigip_network_settings dns = {.service = "dns", .has_name_servers = true, .name_servers = servers,
                                  .name_server_count = 2};
    char *json = NULL;
    assert(bigip_network_settings_json(&dns, &json, NULL) == BIGIP_SUCCEEDED);
    bigip_network_settings *read = NULL;
    assert(bigip_network_settings_parse(json, &read, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(read->service, "dns") == 0 && read->name_server_count == 2 && !read->has_search);
    assert(strcmp(read->name_servers[1], "192.0.2.2") == 0 && !read->has_servers);
    bigip_network_settings_free(read);
    bigip_text_free(json);

    bigip_error *error = NULL;
    dns.service = "ntp";
    assert(bigip_network_settings_json(&dns, &json, &error) == BIGIP_FAILED && json == NULL);
    expect_code(error, "bigip.c.argument");
}

static void a_push_goes_to_json_and_comes_back(void) {
    const bigip_config_sync_peer peers[] = {{"a", "/Common/a"}, {"b", "/Common/b"}};
    const bigip_config_sync_peer twice[] = {{"a", "/Common/a"}, {"a", "/Common/b"}};
    /* A double cannot hold this time stamp. */
    const bigip_config_sync_revision before = {"/Common/a", 8, 7, 7721504115610505323u};
    bigip_config_sync_intent intent = {
        .writer = "a", .previous = before,
        .target = {.group = "/Common/pair", .peers = peers, .peer_count = 2, .expected = before},
    };
    intent.target.expected.id = 9;
    char *json = NULL;
    assert(bigip_config_sync_intent_json(&intent, &json, NULL) == BIGIP_SUCCEEDED);
    char record[1024];
    snprintf(record, sizeof record,
             "{\"id\":\"sync-1\",\"intent\":%s,\"state\":\"attempted\",\"acknowledged\":false,\"evidence\":null}", json);
    bigip_text_free(json);

    bigip_config_sync_record *read = NULL;
    assert(bigip_config_sync_record_parse(record, &read, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(read->state, "attempted") == 0 && read->evidence == NULL);
    assert(read->intent.previous.timestamp == before.timestamp && read->intent.target.expected.id == 9);
    assert(read->intent.target.peer_count == 2 && strcmp(read->intent.target.peers[1].device, "/Common/b") == 0);
    bigip_config_sync_record_free(read);
    assert(bigip_config_sync_record_parse("null", &read, NULL) == BIGIP_SUCCEEDED && read == NULL);

    bigip_error *error = NULL;
    intent.target.peers = twice;
    assert(bigip_config_sync_target_json(&intent.target, &json, &error) == BIGIP_FAILED && json == NULL);
    expect_code(error, "bigip.c.argument");
    assert(bigip_config_sync_target_json(NULL, &json, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.c.argument");
    assert(bigip_stages_parse(NULL, &(bigip_stages *){NULL}, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.c.argument");
}

static void a_workload_status_names_the_unknown_and_the_absent(void) {
    const char *document = "{\"version\":1,\"application\":\"checkout\",\"owner\":\"payments\",\"components\":{"
        "\"a\":{\"kind\":\"ltm/pool\",\"role\":\"edge\",\"name\":\"/P/checkout\","
        "\"spec\":{\"load-balancing-mode\":\"ratio-member\"}},"
        "\"b\":{\"kind\":\"ltm/pool\",\"role\":\"edge\",\"name\":\"/P/new\","
        "\"spec\":{\"load-balancing-mode\":\"ratio-member\"}}}}";
    bigip_fixture_device *lab = fixture();
    bigip_adaptor *adaptor = open_fixture(lab);
    bigip_device *device = device_of(adaptor);
    char *json = NULL;
    bigip_error *error = NULL;
    assert(bigip_device_workload_status(device, document, "{\"edge\":\"east-a\"}", NULL, &json, NULL) == BIGIP_SUCCEEDED);
    bigip_workload_status *status = NULL;
    assert(bigip_workload_status_parse(json, &status, NULL) == BIGIP_SUCCEEDED);
    bigip_text_free(json);
    assert(status->object_count == 2);
    for (size_t i = 0; i < status->object_count; ++i) {
        const bigip_workload_object *object = &status->objects[i];
        const bool absent = strcmp(bigip_key_name(object->key), "/P/new") == 0;
        assert(strcmp(object->state, absent ? "absent" : "unknown") == 0);
        assert(absent ? object->no_status == NULL : strcmp(object->no_status, "not-reported") == 0);
    }
    bigip_workload_status_free(status);
    json = NULL;
    assert(bigip_device_workload_status(device, document, "{\"edge\":\"other\"}", NULL, &json, &error) == BIGIP_FAILED);
    assert(json == NULL);
    expect_code(error, "bigip.preview.path");
    assert(bigip_device_workload_status(device, NULL, "{}", NULL, &json, NULL) == BIGIP_FAILED);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(lab);
}

/* The fixture device has no extension. The replies of one are in the tests of the core and of Node.js. */
static void an_onboarding_error_gives_no_report_and_shows_no_document(void) {
    bigip_fixture_device *lab = fixture();
    bigip_adaptor *adaptor = open_fixture(lab);
    bigip_device *device = device_of(adaptor);
    char *json = NULL;
    bigip_error *error = NULL;
    assert(bigip_device_onboarding_extension(device, NULL, &json, &error) == BIGIP_FAILED && json == NULL);
    expect_code(error, "bigip.rest.400");
    assert(bigip_device_onboarding_preview(device, "{\"password\": fixture-secret}", NULL, &json, &error) == BIGIP_FAILED);
    assert(strstr(bigip_error_message(error), "fixture-secret") == NULL);
    expect_code(error, "bigip.c.argument");
    assert(bigip_device_onboarding_task(device, "../info", NULL, &json, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.key.invalid");
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(lab);
}

#define DO_ROOT "/mgmt/shared/declarative-onboarding"
#define DO_TASK "d7b29a78-374f-4d15-ae25-90e23bfc312c"

static bool read_onboarding_result(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    unsigned *calls = context;
    ++*calls;
    const char *body;
    assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
    if (strcmp(request->target, DO_ROOT "/info") == 0) {
        body = "{\"version\":\"1.49.0\",\"schemaCurrent\":\"1.47.0\",\"schemaMinimum\":\"1.0.0\"}";
    } else {
        assert(strcmp(request->target, DO_ROOT "/task/" DO_TASK) == 0);
        if (*calls == 5) {
            body = "{\"id\":\"" DO_TASK "\"}";
        } else if (*calls == 6) {
            body = "{\"id\":\"5117f67a-3eec-41ca-b501-54c66112ceb2\"}";
        } else {
            body = "{\"id\":\"" DO_TASK "\",\"result\":{\"status\":\"ERROR\",\"code\":422,"
                   "\"message\":\"01070623:3: worked example rolled back\"}}";
        }
    }
    return bigip_rest_answer_set_status(answer, 200) && bigip_rest_answer_add_body(answer, body, strlen(body));
}

static void onboarding_results_lend_fields_and_keep_json_available(void) {
    unsigned reads = 0;
    const bigip_exchange *exchange = bigip_exchange_new(read_onboarding_result, &reads, NULL, NULL);
    bigip_adaptor *adaptor = open_driver(exchange, NULL);
    bigip_exchange_free(exchange);
    bigip_device *device = device_of(adaptor);
    bigip_error *error = NULL;
    bigip_onboarding_extension *extension = NULL;

    bigip_call *cancelled = bigip_call_new(0);
    bigip_call_cancel(cancelled);
    assert(bigip_onboarding_extension_read(device, cancelled, &extension, &error) == BIGIP_FAILED);
    assert(extension == NULL && reads == 0);
    expect_code(error, "bigip.wait.cancelled");
    bigip_call_free(cancelled);

    assert(bigip_onboarding_extension_read(device, NULL, &extension, &error) == BIGIP_SUCCEEDED);
    assert(extension != NULL && error == NULL && reads == 1);
    char *json = NULL;
    assert(bigip_device_onboarding_extension(device, NULL, &json, &error) == BIGIP_SUCCEEDED);
    assert(strstr(json, "\"schema_current\":\"1.47.0\"") && reads == 2);
    bigip_text_free(json);

    bigip_onboarding_task *failed = NULL;
    assert(bigip_onboarding_task_read(device, "../info", NULL, &failed, &error) == BIGIP_FAILED);
    assert(failed == NULL && reads == 2);
    expect_code(error, "bigip.key.invalid");
    assert(bigip_onboarding_task_read(device, DO_TASK, NULL, &failed, &error) == BIGIP_SUCCEEDED);
    assert(failed != NULL && error == NULL && reads == 3);
    assert(bigip_device_onboarding_task(device, DO_TASK, NULL, &json, &error) == BIGIP_SUCCEEDED);
    assert(strstr(json, "\"message_id\":\"01070623\"") && reads == 4);
    bigip_text_free(json);
    bigip_onboarding_task *unknown = NULL;
    assert(bigip_onboarding_task_read(device, DO_TASK, NULL, &unknown, &error) == BIGIP_SUCCEEDED);
    assert(unknown != NULL && error == NULL && reads == 5);
    bigip_onboarding_task *different = NULL;
    assert(bigip_onboarding_task_read(device, DO_TASK, NULL, &different, &error) == BIGIP_FAILED);
    assert(different == NULL && reads == 6);
    expect_code(error, "bigip.rest.reply");

    bigip_device_free(device);
    bigip_adaptor_free(adaptor);

    assert(strcmp(bigip_onboarding_extension_version(extension), "1.49.0") == 0);
    assert(strcmp(bigip_onboarding_extension_schema_current(extension), "1.47.0") == 0);
    assert(strcmp(bigip_onboarding_extension_schema_minimum(extension), "1.0.0") == 0);
    assert(strcmp(bigip_onboarding_task_id(failed), DO_TASK) == 0);
    assert(bigip_onboarding_task_get_state(failed) == BIGIP_ONBOARDING_TASK_FAILED);
    uint16_t code = 0;
    assert(bigip_onboarding_task_result_code(failed, &code) && code == 422);
    assert(bigip_onboarding_task_rolled_back(failed));
    assert(strcmp(bigip_onboarding_task_message_id(failed), "01070623") == 0);
    assert(bigip_onboarding_task_get_state(unknown) == BIGIP_ONBOARDING_TASK_UNKNOWN);
    assert(!bigip_onboarding_task_result_code(unknown, &code) && code == 422);
    assert(!bigip_onboarding_task_rolled_back(unknown));
    assert(bigip_onboarding_task_message_id(unknown) == NULL);
    bigip_onboarding_task_free(unknown);
    bigip_onboarding_task_free(failed);
    bigip_onboarding_extension_free(extension);
}
#undef DO_TASK
#undef DO_ROOT

/* The close itself is in the tests of the core and of Node.js. */
static void expect_not_closable(const bigip_run *run) {
    char *json = NULL;
    bigip_error *error = NULL;
    assert(bigip_run_review(run, NULL, &json, &error) == BIGIP_FAILED && json == NULL);
    expect_code(error, "bigip.run.not-closable");
    bigip_run_status *status = NULL;
    assert(bigip_run_close(run, "0", "engineer", " ", NULL, &status, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.run.closure");
    assert(bigip_run_close(run, "0", "engineer", "done", NULL, &status, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.run.not-closable");
    assert(bigip_run_status_of(run, NULL, &status, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_run_status_closed(status) == NULL && bigip_run_status_closed(NULL) == NULL);
    bigip_run_status_free(status);
}

static void a_transaction_commits_and_reverts(void) {
    bigip_fixture_device *lab = fixture();
    bigip_adaptor *adaptor = open_fixture(lab);
    bigip_device *device = device_of(adaptor);
    bigip_key *pool = key_of(device, "ltm/pool", POOL);
    bigip_transaction *tx = NULL;
    const char *declaration = "{\"partition\":\"P\",\"name\":\"shop\",\"resources\":["
        "{\"kind\":\"tm:ltm:pool\",\"properties\":{\"name\":\"web\"}}]}";
    bigip_transaction *workload = NULL;
    assert(bigip_device_declared_workload(device, declaration, "payments", "shop", &workload, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_transaction_request_id(workload), "shop") == 0);
    bigip_transaction_free(workload);
    workload = NULL;
    assert(bigip_device_declared_retirement(device, "shop", "payments", NULL, &workload, NULL) == BIGIP_FAILED);
    assert(workload == NULL);
    assert(bigip_device_declared_retirement(device, "/P/shop", "", NULL, &workload, NULL) == BIGIP_FAILED);
    assert(workload == NULL);
    assert(bigip_device_declared_retirement(device, "/P/shop", "payments", "retire-shop", &workload, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_transaction_request_id(workload), "retire-shop") == 0);
    bigip_transaction_free(workload);
    workload = NULL;
    const char *as3 = "{\"class\":\"ADC\",\"schemaVersion\":\"3.50.0\",\"Shop\":{\"class\":\"Tenant\","
        "\"Web\":{\"class\":\"Application\",\"template\":\"generic\"}}}";
    bigip_error *draft_error = NULL;
    assert(bigip_device_as3_workload(device, as3, "Other", "payments", NULL, &workload, &draft_error) == BIGIP_FAILED);
    expect_code(draft_error, "bigip.preview.path");
    assert(workload == NULL);
    assert(bigip_device_as3_workload(device, as3, "Shop", "payments", "shop-as3", &workload, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_transaction_request_id(workload), "shop-as3") == 0);
    assert(bigip_transaction_compare(workload, NULL, NULL) == BIGIP_FAILED);
    bigip_transaction_free(workload);
    assert(bigip_device_transaction(device, "change-1", &tx, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_transaction_request_id(tx), "change-1") == 0);
    set_ratio(tx, pool, WEB1, 5);

    bigip_error *error = NULL;
    const char *path[] = {"members", WEB1, "ratio"};
    bigip_data null = {.type = BIGIP_DATA_NONE};
    assert(bigip_transaction_set(tx, pool, path, 3, &null, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.c.argument");

    bigip_preview *preview = NULL;
    assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
    assert(!bigip_preview_ready(preview) && bigip_preview_blocker_count(preview) == 0);
    assert(strstr(bigip_preview_json(preview), "\"requirements\":[\"ltm pool /P/checkout\"]") != NULL);
    bigip_preview_free(preview);

    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_preview_ready(preview) && bigip_preview_change_count(preview) == 1);
    assert(strstr(bigip_preview_json(preview), "\"requirements\"") == NULL);
    const bigip_change *change = bigip_preview_change_at(preview, 0);
    assert(strcmp(change->classification, "managed_change") == 0);
    assert(strcmp(bigip_key_kind(change->key), "ltm/pool") == 0 &&
           strcmp(bigip_key_name(change->key), POOL) == 0);
    assert(bigip_key_parent(change->key) == NULL);
    assert(change->path_count == 3 && strcmp(change->path[1], WEB1) == 0);
    assert(change->before.type == BIGIP_DATA_INTEGER && change->before.integer == 2);
    assert(strcmp(change->operation, "set") == 0 && change->value.integer == 5);
    assert(strlen(bigip_preview_digest(preview)) == 64);
    bigip_preview_free(preview);

    bigip_run *before = NULL;
    assert(!bigip_transaction_run(tx, &before) && before == NULL);
    assert(bigip_transaction_find_run(tx, NULL, &before, NULL) == BIGIP_SUCCEEDED && before == NULL);
    bigip_outcome *outcome = NULL;
    assert(bigip_transaction_commit(tx, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome) && bigip_outcome_attempt(outcome) != NULL);
    assert(ratio(lab, WEB1) == 5 && ratio(lab, WEB2) == 1);

    bigip_run *run = NULL;
    assert(bigip_transaction_run(tx, &run));
    expect_not_closable(run);
    bigip_run *found = NULL;
    assert(bigip_adaptor_run(adaptor, bigip_run_id(run), NULL, &found, NULL) == BIGIP_SUCCEEDED);
    bigip_run_status *status = NULL;
    assert(bigip_run_status_of(found, NULL, &status, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_run_status_state(status), "committed") == 0);
    assert(strcmp(bigip_run_status_id(status), bigip_run_id(run)) == 0);
    assert(bigip_run_status_cause(status) == NULL);

    /* The same change finds its run before a load, and another change does not. */
    bigip_transaction *again = NULL;
    assert(bigip_device_transaction(device, "change-1", &again, NULL) == BIGIP_SUCCEEDED);
    set_ratio(again, pool, WEB1, 5);
    bigip_run *earlier = NULL;
    bigip_call *call = bigip_call_new(10000);
    assert(bigip_transaction_find_run(again, call, &earlier, NULL) == BIGIP_SUCCEEDED);
    bigip_call_free(call);
    assert(strcmp(bigip_run_id(earlier), bigip_run_id(run)) == 0);
    bigip_run_free(earlier);
    assert(bigip_transaction_run(again, &earlier));
    bigip_run_free(earlier);
    bigip_transaction_free(again);
    assert(bigip_device_transaction(device, "change-1", &again, NULL) == BIGIP_SUCCEEDED);
    set_ratio(again, pool, WEB1, 6);
    assert(bigip_transaction_find_run(again, NULL, &earlier, &error) == BIGIP_FAILED && earlier == NULL);
    expect_code(error, "bigip.request.reused");
    bigip_transaction_free(again);

    bigip_outcome *reverted = NULL;
    assert(bigip_outcome_revert(outcome, NULL, &reverted, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(reverted) && ratio(lab, WEB1) == 2);

    bigip_run_status_free(status);
    bigip_run_free(found);
    bigip_run_free(run);
    bigip_outcome_free(reverted);
    bigip_outcome_free(outcome);
    bigip_transaction_free(tx);
    bigip_key_free(pool);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(lab);
}

static bigip_key *member_of(const bigip_key *pool, const char *name) {
    bigip_key *member = NULL;
    assert(bigip_key_part(pool, "ltm/pool/members", name, &member, NULL) == BIGIP_SUCCEEDED);
    return member;
}

static void a_named_entry_is_added_or_deleted(void) {
    static const char WEB3[] = "/P/web3:8443";
    bigip_fixture_device *lab = fixture();
    bigip_adaptor *adaptor = open_fixture(lab);
    bigip_device *device = device_of(adaptor);
    bigip_key *pool = key_of(device, "ltm/pool", POOL);
    bigip_key *web1 = member_of(pool, WEB1), *web3 = member_of(pool, WEB3);
    const bigip_key *parent = bigip_key_parent(web3);
    assert(strcmp(bigip_key_kind(web3), "ltm/pool/members") == 0 &&
           strcmp(bigip_key_name(web3), WEB3) == 0);
    assert(strcmp(bigip_key_kind(parent), "ltm/pool") == 0 &&
           strcmp(bigip_key_name(parent), POOL) == 0);
    assert(bigip_key_parent(parent) == NULL);

    bigip_key *none = NULL;
    bigip_error *error = NULL;
    assert(bigip_key_part(NULL, "ltm/pool/members", WEB3, &none, &error) == BIGIP_FAILED &&
           none == NULL);
    expect_code(error, "bigip.c.argument");
    assert(bigip_key_part(pool, "ltm/pool/members", NULL, &none, &error) == BIGIP_FAILED &&
           none == NULL);
    expect_code(error, "bigip.c.argument");

    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(device, "members-1", &tx, NULL) == BIGIP_SUCCEEDED);
    const bigip_field_value fields[] = {
        {"ratio", {.type = BIGIP_DATA_INTEGER, .integer = 5}, NULL}};
    assert(bigip_transaction_add(tx, web3, fields, 1, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_delete(tx, web1, NULL) == BIGIP_SUCCEEDED);
    bigip_key_free(pool); /* A part does not need the key that made it. */
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_preview *preview = NULL;
    assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_preview_ready(preview) && bigip_preview_change_count(preview) == 2);
    const bigip_key *changed = bigip_preview_change_at(preview, 0)->key;
    assert(strcmp(bigip_key_name(changed), WEB3) == 0);
    assert(strcmp(bigip_key_name(bigip_key_parent(changed)), POOL) == 0);
    bigip_preview_free(preview);
    bigip_outcome *outcome = NULL;
    assert(bigip_transaction_commit(tx, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome));
    bigip_outcome_free(outcome);
    assert(ratio(lab, WEB3) == 5 && ratio(lab, WEB2) == 1);

    bigip_transaction_free(tx);
    bigip_key_free(web1);
    bigip_key_free(web3);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(lab);
}

static void edits_converge_pending_and_a_stored_preview(void) {
    bigip_fixture_device *lab = fixture();
    bigip_adaptor *adaptor = open_fixture(lab);
    bigip_device *device = device_of(adaptor);
    bigip_key *pool = key_of(device, "ltm/pool", POOL);

    bigip_transaction *later = NULL;
    assert(bigip_device_transaction(device, NULL, &later, NULL) == BIGIP_SUCCEEDED);
    bigip_field_value pending[] = {{.name = "description", .pending = "the cloud address"}};
    assert(bigip_transaction_converge(later, pool, pending, 1, NULL, 0, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_load(later, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_preview *preview = NULL;
    bigip_error *error = NULL;
    assert(bigip_transaction_qualify(later, NULL, &preview, &error) == BIGIP_FAILED && preview == NULL);
    expect_code(error, "bigip.preview.pending");

    bigip_transaction *planned = NULL;
    assert(bigip_device_transaction(device, "plan-1", &planned, NULL) == BIGIP_SUCCEEDED);
    set_ratio(planned, pool, WEB1, 7);
    assert(bigip_transaction_load(planned, NULL, NULL) == BIGIP_SUCCEEDED);
    char *stored = NULL;
    assert(bigip_transaction_stored(planned, &stored, NULL) == BIGIP_SUCCEEDED);
    assert(strstr(stored, "\"digest\"") != NULL);

    bigip_adaptor *other = open_fixture(lab);
    bigip_device *again = device_of(other);
    bigip_transaction *restored = NULL;
    assert(bigip_device_restore(again, stored, &restored, NULL) == BIGIP_SUCCEEDED);
    bigip_outcome *outcome = NULL;
    assert(bigip_transaction_commit(restored, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome) && ratio(lab, WEB1) == 7);
    bigip_transaction *broken = NULL;
    assert(bigip_device_restore(again, "{\"version\":0}", &broken, &error) == BIGIP_FAILED);
    bigip_error_free(error);

    bigip_text_free(stored);
    bigip_outcome_free(outcome);
    bigip_transaction_free(restored);
    bigip_transaction_free(planned);
    bigip_transaction_free(later);
    bigip_device_free(again);
    bigip_adaptor_free(other);
    bigip_key_free(pool);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(lab);
}

// A driver of the program: it gives each request to the fixture, and can wait before a write.
typedef struct {
    const bigip_fixture_device *device;
    long pause_ms;
    int calls;
    bool by_reply; /* Forward through bigip_fixture_device_exchange(), and copy the reply. */
} driver_state;

static bool copy_reply(const bigip_rest_response *reply, bigip_rest_answer *answer) {
    if (!bigip_rest_answer_set_status(answer, bigip_rest_response_status(reply))) return false;
    for (size_t i = 0; i < bigip_rest_response_header_count(reply); ++i) {
        bigip_rest_header header;
        char name[256], value[1024];
        if (!bigip_rest_response_header(reply, i, &header) || header.name.length >= sizeof name ||
            header.value.length >= sizeof value) {
            return false;
        }
        memcpy(name, header.name.data, header.name.length);
        name[header.name.length] = 0;
        memcpy(value, header.value.data, header.value.length);
        value[header.value.length] = 0;
        if (!bigip_rest_answer_add_header(answer, name, value)) return false;
    }
    bigip_bytes body = bigip_rest_response_body(reply);
    return bigip_rest_answer_add_body(answer, body.data, body.length);
}

static bool send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    driver_state *state = context;
    ++state->calls;
    if (state->pause_ms > 0 && strcmp(request->method, "GET") != 0) {
        struct timespec pause = {0, state->pause_ms * 1000000L};
        nanosleep(&pause, NULL);
    }
    if (!state->by_reply) return bigip_fixture_device_answer(state->device, request, answer);
    const bigip_rest_response *reply = NULL;
    if (bigip_fixture_device_exchange(state->device, request, &reply, NULL) != BIGIP_SUCCEEDED) return false;
    bool copied = copy_reply(reply, answer);
    bigip_rest_response_free(reply);
    return copied;
}

static bool resolve(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    (void)context;
    if (strcmp(lookup->location, "probe-v1") != 0) return true;
    static const char dummy[] = "dummy-one";
    return bigip_secret_answer_set(answer, dummy, strlen(dummy));
}

static void release_password(void *context) {
    ++*(int *)context;
}

static bool no_password(void *context, const char *authority, const char *account, bigip_secret_answer *answer) {
    (void)context, (void)authority, (void)account, (void)answer;
    return false;
}

static void refused_credentials_stay_with_the_caller(void) {
    int releases = 0;
    bigip_providers *providers = bigip_providers_in_memory();
    assert(!bigip_providers_set_credentials(providers, NULL, &releases, release_password));
    assert(!bigip_providers_set_credentials(NULL, no_password, &releases, release_password));
    assert(releases == 0);
    assert(bigip_providers_set_credentials(providers, no_password, &releases, release_password));
    assert(releases == 0);
    bigip_providers_free(providers);
    assert(releases == 1);
}

static void a_driver_of_the_program_carries_a_secret(void) {
    bigip_fixture_device *plain = fixture();
    bigip_fixture_device *lab = bigip_fixture_device_verified(plain);
    assert(bigip_fixture_device_add_monitor(lab, "/P/probe", 5));
    driver_state state = {.device = lab};
    const bigip_exchange *driver = bigip_exchange_new(send_request, &state, NULL, NULL);
    bigip_exchange_set_verifies_tls(driver, true);
    const bigip_secret_resolver *resolver = bigip_secret_resolver_new(resolve, NULL, NULL, NULL);
    bigip_providers *providers = bigip_providers_in_memory();
    assert(bigip_providers_set_secrets(providers, resolver));
    bigip_adaptor *adaptor = open_driver(driver, providers);
    bigip_device *device = device_of(adaptor);
    bigip_key *probe = key_of(device, "ltm/monitor/http", "/P/probe");

    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    const char *path[] = {"password"};
    bigip_secret_token token = {.secret = "probe-v1"};
    assert(bigip_transaction_secret(tx, probe, path, 1, &token, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_preview *preview = NULL;
    assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
    assert(strstr(bigip_preview_json(preview), "dummy") == NULL);
    // No record gives the secret that it replaces, so the step has no inverse: the preview
    // says so, and the commit needs an accept.
    assert(bigip_preview_irreversible_count(preview) == 1);
    const bigip_error *step = bigip_preview_irreversible_at(preview, 0);
    assert(strcmp(bigip_error_code(step), "bigip.preview.irreversible") == 0);
    assert(strstr(bigip_error_message(step), "password") != NULL);
    assert(strstr(bigip_error_record(step), "/P/probe") != NULL);
    assert(bigip_preview_irreversible_at(preview, 1) == NULL);
    bigip_outcome *outcome = NULL;
    bigip_error *error = NULL;
    assert(bigip_transaction_commit(tx, NULL, &outcome, &error) == BIGIP_FAILED);
    assert(strcmp(bigip_error_class(error), "invalid") == 0);
    expect_code(error, "bigip.qualify.irreversible");
    assert(!bigip_fixture_device_has_password(lab, "/P/probe"));
    assert(bigip_transaction_accept_irreversible(tx, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_forbid_irreversible(tx, NULL) == BIGIP_SUCCEEDED);
    error = NULL;
    assert(bigip_transaction_commit(tx, NULL, &outcome, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.call.irreversible");
    bigip_transaction_free(tx);

    tx = NULL;
    assert(bigip_device_transaction(device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_secret(tx, probe, path, 1, &token, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_accept_irreversible(tx, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_commit(tx, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome) && bigip_fixture_device_has_password(lab, "/P/probe"));
    assert(state.calls > 0);

    // The revert has no earlier value to write, so an accept does not let it go.
    bigip_outcome_accept_irreversible(outcome);
    bigip_outcome_forbid_irreversible(outcome);
    bigip_outcome_accept_irreversible(NULL);
    bigip_outcome *reverted = NULL;
    error = NULL;
    assert(bigip_outcome_revert(outcome, NULL, &reverted, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.revert.irreversible");

    bigip_preview_free(preview);
    bigip_outcome_free(outcome);
    bigip_transaction_free(tx);
    bigip_key_free(probe);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_providers_free(providers);
    bigip_secret_resolver_free(resolver);
    bigip_exchange_free(driver);
    bigip_fixture_device_free(lab);
    bigip_fixture_device_free(plain);
}

/* A device with no iApp service and no AS3, and a folder for the service. */
static bool answer_iapp(void *context, const bigip_rest_message *request,
                        bigip_rest_answer *answer) {
    (void)context;
    static const char body[] = "{\"fullPath\":\"/P\"}";
    bool absent = strstr(request->target, "/application/service/") || strstr(request->target, "~appsvcs");
    return bigip_rest_answer_set_status(answer, absent ? 404 : 200) &&
           bigip_rest_answer_add_header(answer, "Content-Type", "application/json") &&
           bigip_rest_answer_add_body(answer, body, strlen(body));
}

static void the_inputs_of_an_iapp_give_a_warning(void) {
    bigip_adaptor *adaptor =
        open_driver(bigip_exchange_new(answer_iapp, NULL, NULL, NULL), bigip_providers_in_memory());
    bigip_device *device = device_of(adaptor);
    bigip_key *service = key_of(device, "sys/application/service", "/P/shop.app/shop");
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    const char *review[] = {"review"};
    bigip_data template = {.type = BIGIP_DATA_TEXT,
                           .text = "{\"path\":\"/P/web\",\"generation\":5}"};
    assert(bigip_transaction_set(tx, service, review, 1, &template, NULL) == BIGIP_SUCCEEDED);
    const char *parameters[] = {"parameters"};
    bigip_secret_token token = {.secret = "inputs", .version = "v1"};
    assert(bigip_transaction_secret(tx, service, parameters, 1, &token, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_preview *preview = NULL;
    assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_preview_blocker_count(preview) == 0);
    assert(bigip_preview_warning_count(preview) == 1);
    const bigip_error *warning = bigip_preview_warning_at(preview, 0);
    assert(strcmp(bigip_error_target(warning), "sys application service /P/shop.app/shop") == 0);
    assert(strstr(bigip_error_message(warning), "a double quote or a backslash") != NULL);
    assert(bigip_preview_warning_at(preview, 1) == NULL && bigip_preview_warning_count(NULL) == 0);
    bigip_preview_free(preview);
    bigip_transaction_free(tx);
    bigip_key_free(service);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
}

static void a_limit_ends_the_wait_and_not_the_run(void) {
    bigip_fixture_device *lab = fixture();
    driver_state state = {.device = lab, .pause_ms = 150, .by_reply = true};
    const bigip_exchange *driver = bigip_exchange_new(send_request, &state, NULL, NULL);
    bigip_adaptor *adaptor = open_driver(driver, NULL);
    bigip_device *device = device_of(adaptor);
    bigip_key *pool = key_of(device, "ltm/pool", POOL);
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(device, "late", &tx, NULL) == BIGIP_SUCCEEDED);
    set_ratio(tx, pool, WEB1, 6);

    // The limit passes after the admission, while the driver holds the write.
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_outcome *outcome = NULL;
    bigip_error *error = NULL;
    bigip_call *call = bigip_call_new(300);
    assert(bigip_transaction_commit(tx, call, &outcome, &error) == BIGIP_FAILED && outcome == NULL);
    bigip_call_free(call);
    assert(strcmp(bigip_error_class(error), "cancelled") == 0);
    expect_code(error, "bigip.wait.timeout");

    bigip_run *run = NULL;
    for (int i = 0; i < 500 && !bigip_transaction_run(tx, &run); ++i) {
        struct timespec pause = {0, 10 * 1000000L};
        nanosleep(&pause, NULL);
    }
    assert(run != NULL);
    assert(bigip_run_outcome(run, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome) && ratio(lab, WEB1) == 6);
    assert(bigip_fixture_device_commits(lab) == 1);

    bigip_outcome_free(outcome);
    bigip_run_free(run);
    bigip_transaction_free(tx);
    bigip_key_free(pool);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_exchange_free(driver);
    bigip_fixture_device_free(lab);
}

typedef struct {
    driver_state base;
    uint64_t call; /* the number of the call that the last request served */
} call_state;

static bool note_call(void *context, const bigip_rest_message *message, bigip_rest_answer *answer) {
    call_state *state = context;
    state->call = bigip_call_current();
    return send_request(&state->base, message, answer);
}

static void a_callback_finds_the_call_that_it_serves(void) {
    bigip_fixture_device *lab = fixture();
    call_state state = {.base = {.device = lab}};
    const bigip_exchange *driver = bigip_exchange_new(note_call, &state, NULL, NULL);
    bigip_adaptor *adaptor = open_driver(driver, NULL);
    bigip_device *device = device_of(adaptor);
    bigip_key *pool = key_of(device, "ltm/pool", POOL);
    bigip_call *calls[] = {bigip_call_new(0), bigip_call_new(60000), NULL};
    assert(bigip_call_id(calls[0]) != bigip_call_id(calls[1]) && bigip_call_id(NULL) == 0);
    for (size_t i = 0; i < 3; ++i) {
        bigip_transaction *tx = NULL;
        assert(bigip_device_transaction(device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
        set_ratio(tx, pool, WEB1, 7);
        state.call = UINT64_MAX;
        assert(bigip_transaction_load(tx, calls[i], NULL) == BIGIP_SUCCEEDED);
        assert(state.call == bigip_call_id(calls[i]));
        bigip_transaction_free(tx);
        bigip_call_free(calls[i]);
    }
    assert(bigip_call_current() == 0);
    bigip_key_free(pool);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_exchange_free(driver);
    bigip_fixture_device_free(lab);
}

static void *cancel_later(void *call) {
    struct timespec pause = {0, 300 * 1000000L};
    nanosleep(&pause, NULL);
    bigip_call_cancel(call);
    return NULL;
}

static void a_cancel_from_another_thread_ends_the_wait_and_not_the_run(void) {
    bigip_fixture_device *lab = fixture();
    driver_state state = {.device = lab, .pause_ms = 200, .by_reply = true};
    const bigip_exchange *driver = bigip_exchange_new(send_request, &state, NULL, NULL);
    bigip_adaptor *adaptor = open_driver(driver, NULL);
    bigip_device *device = device_of(adaptor);
    bigip_key *pool = key_of(device, "ltm/pool", POOL);

    // A call that was cancelled before the wait starts no work.
    bigip_call *done = bigip_call_new(0);
    bigip_call_cancel(done);
    assert(bigip_call_cancelled(done));
    bigip_transaction *early = NULL;
    assert(bigip_device_transaction(device, "early", &early, NULL) == BIGIP_SUCCEEDED);
    set_ratio(early, pool, WEB1, 7);
    bigip_outcome *outcome = NULL;
    bigip_error *error = NULL;
    assert(bigip_transaction_commit(early, done, &outcome, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.wait.cancelled");
    bigip_run *none = NULL;
    assert(!bigip_transaction_run(early, &none) && none == NULL);
    bigip_call_free(done);

    // A cancel from another thread ends a wait in progress.
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(device, "cancelled", &tx, NULL) == BIGIP_SUCCEEDED);
    set_ratio(tx, pool, WEB1, 8);
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_call *call = bigip_call_new(0);
    pthread_t canceller;
    assert(pthread_create(&canceller, NULL, cancel_later, call) == 0);
    assert(bigip_transaction_commit(tx, call, &outcome, &error) == BIGIP_FAILED && outcome == NULL);
    assert(strcmp(bigip_error_class(error), "cancelled") == 0);
    expect_code(error, "bigip.wait.cancelled");
    assert(pthread_join(canceller, NULL) == 0);
    bigip_call_free(call);

    bigip_run *run = NULL;
    for (int i = 0; i < 500 && !bigip_transaction_run(tx, &run); ++i) {
        struct timespec pause = {0, 10 * 1000000L};
        nanosleep(&pause, NULL);
    }
    assert(run != NULL);
    assert(bigip_run_outcome(run, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome) && ratio(lab, WEB1) == 8);
    assert(bigip_fixture_device_commits(lab) == 1);

    bigip_outcome_free(outcome);
    bigip_run_free(run);
    bigip_transaction_free(tx);
    bigip_transaction_free(early);
    bigip_key_free(pool);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_exchange_free(driver);
    bigip_fixture_device_free(lab);
}

static bigip_transaction *switch_transaction(bigip_fixture_device *lab, bigip_device *device,
                                             bigip_key **pool, bigip_key **item) {
    assert(bigip_fixture_device_add_portal(lab, "/P/portal"));
    *pool = key_of(device, "ltm/pool", POOL);
    *item = key_of(device, "apm/policy/policy-item", "/P/portal_ent");
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    const char *caption[] = {"caption"};
    bigip_data text = {.type = BIGIP_DATA_TEXT, .text = "Begin"};
    assert(bigip_transaction_set(tx, *item, caption, 1, &text, NULL) == BIGIP_SUCCEEDED);
    set_ratio(tx, *pool, WEB1, 7);
    return tx;
}

static void a_prepared_transaction_switches_on_commit_or_stops(void) {
    bigip_fixture_device *lab = fixture();
    bigip_adaptor *adaptor = open_fixture(lab);
    bigip_device *device = device_of(adaptor);
    bigip_key *pool = NULL, *item = NULL;

    bigip_transaction *tx = switch_transaction(lab, device, &pool, &item);
    bigip_error *error = NULL;
    assert(bigip_transaction_set_hold_limit(tx, 120, &error) == BIGIP_SUCCEEDED);
    bigip_prepared *prepared = NULL;
    assert(bigip_transaction_prepare(tx, NULL, &prepared, &error) == BIGIP_SUCCEEDED);
    assert(error == NULL && prepared != NULL);
    assert(ratio(lab, WEB1) == 2 && bigip_fixture_device_locks(lab) == 6);
    bigip_preview *preview = NULL;
    assert(bigip_prepared_preview(prepared, &preview) && bigip_preview_ready(preview));
    bigip_run *run = NULL;
    assert(bigip_prepared_run(prepared, &run));
    bigip_run_status *status = NULL;
    assert(bigip_run_status_of(run, NULL, &status, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_run_status_state(status), "prepared") == 0);
    bigip_outcome *outcome = NULL;
    assert(bigip_prepared_commit(prepared, NULL, &outcome, &error) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome));
    assert(ratio(lab, WEB1) == 7 && bigip_fixture_device_locks(lab) == 0);
    // Commit uses the handle up.
    assert(bigip_prepared_stop(prepared, NULL, &status, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.prepare.done");
    error = NULL;
    bigip_outcome_free(outcome);
    bigip_run_status_free(status);
    bigip_run_free(run);
    bigip_preview_free(preview);
    bigip_prepared_free(prepared);
    bigip_transaction_free(tx);

    // A stop gives up the locks and leaves traffic alone.
    bigip_key_free(pool);
    bigip_key_free(item);
    tx = NULL;
    bigip_transaction *second = NULL;
    assert(bigip_device_transaction(device, NULL, &second, NULL) == BIGIP_SUCCEEDED);
    const char *caption[] = {"caption"};
    bigip_data text = {.type = BIGIP_DATA_TEXT, .text = "Again"};
    item = key_of(device, "apm/policy/policy-item", "/P/portal_ent");
    pool = key_of(device, "ltm/pool", POOL);
    assert(bigip_transaction_set(second, item, caption, 1, &text, NULL) == BIGIP_SUCCEEDED);
    set_ratio(second, pool, WEB1, 3);
    assert(bigip_transaction_prepare(second, NULL, &prepared, &error) == BIGIP_SUCCEEDED);
    assert(bigip_prepared_stop(prepared, NULL, &status, &error) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_run_status_state(status), "stopped") == 0);
    assert(strcmp(bigip_error_class(bigip_run_status_cause(status)), "cancelled") == 0);
    assert(ratio(lab, WEB1) == 7 && bigip_fixture_device_locks(lab) == 0);
    bigip_run_status_free(status);
    bigip_prepared_free(prepared);
    bigip_transaction_free(second);
    bigip_key_free(item);
    bigip_key_free(pool);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(lab);
}

static void an_owner_that_traffic_uses_changes_by_copy_or_in_place(void) {
    bigip_fixture_device *lab = fixture();
    assert(bigip_fixture_device_add_portal(lab, "/P/portal"));
    assert(bigip_fixture_device_serve(lab, "/P/vs", "/P/portal"));
    bigip_adaptor *adaptor = open_fixture(lab);
    bigip_device *device = device_of(adaptor);
    bigip_key *item = key_of(device, "apm/policy/policy-item", "/P/portal_ent");
    bigip_key *profile = key_of(device, "apm/profile/access", "/P/portal");
    bigip_key *pool = key_of(device, "ltm/pool", POOL);
    const char *caption[] = {"caption"};
    bigip_data text = {.type = BIGIP_DATA_TEXT, .text = "Begin"};

    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_set(tx, item, caption, 1, &text, NULL) == BIGIP_SUCCEEDED);
    bigip_error *error = NULL;
    assert(bigip_transaction_activation(tx, profile, "maybe", &error) == BIGIP_FAILED);
    assert(strcmp(bigip_error_class(error), "invalid") == 0);
    bigip_error_free(error);
    assert(bigip_transaction_activation(tx, profile, "in-place", NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_preview *preview = NULL;
    assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_preview_ready(preview));
    assert(bigip_preview_in_place_count(preview) == 1);
    const bigip_error *owner = bigip_preview_in_place_at(preview, 0);
    assert(strcmp(bigip_error_code(owner), "bigip.activation.in-place") == 0);
    assert(strstr(bigip_error_message(owner), "before the switch") != NULL);
    assert(bigip_preview_in_place_at(preview, 1) == NULL);
    bigip_preview_free(preview);
    bigip_outcome *outcome = NULL;
    assert(bigip_transaction_commit(tx, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome));
    // In place: the virtual server keeps the profile, with no copy.
    assert(bigip_fixture_device_virtual_profiles(lab, "/P/vs") == 2);
    bigip_outcome_free(outcome);
    bigip_transaction_free(tx);

    // No change went through a copy, so traffic uses the profile itself.
    bigip_key *copy = profile;
    char *version = (char *)"";
    assert(bigip_device_present_copy(device, profile, NULL, &copy, &version, NULL) == BIGIP_SUCCEEDED);
    assert(copy == NULL && version == NULL);
    assert(bigip_device_present_copy(device, NULL, NULL, &copy, &version, NULL) == BIGIP_FAILED);
    assert(bigip_transaction_follow_copies(NULL, NULL) == BIGIP_FAILED);

    // An edit of an original can follow its copy.
    for (int i = 0; i < 2; ++i) {
        tx = NULL;
        text.text = i == 0 ? "First" : "Second";
        assert(bigip_device_transaction(device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
        if (i == 0) assert(bigip_transaction_activation(tx, profile, "copy", NULL) == BIGIP_SUCCEEDED);
        else assert(bigip_transaction_follow_copies(tx, NULL) == BIGIP_SUCCEEDED);
        assert(bigip_transaction_set(tx, item, caption, 1, &text, NULL) == BIGIP_SUCCEEDED);
        assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
        assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
        assert(bigip_preview_ready(preview));
        bigip_preview_free(preview);
        if (i == 0) {
            assert(bigip_transaction_commit(tx, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
            bigip_outcome_free(outcome);
        }
        bigip_transaction_free(tx);
    }
    assert(bigip_device_present_copy(device, profile, NULL, &copy, &version, NULL) == BIGIP_SUCCEEDED);
    assert(strncmp(bigip_key_name(copy), "/P/portal_g", 11) == 0 && version[0] != '\0');
    bigip_key_free(copy);
    bigip_text_free(version);

    // A kind without a choice of activation is a blocker.
    tx = NULL;
    assert(bigip_device_transaction(device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_activation(tx, pool, "copy", NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
    assert(!bigip_preview_ready(preview));
    assert(strcmp(bigip_error_code(bigip_preview_blocker_at(preview, 0)), "bigip.activation.kind") == 0);
    bigip_preview_free(preview);
    bigip_transaction_free(tx);
    bigip_key_free(pool);
    bigip_key_free(profile);
    bigip_key_free(item);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(lab);
}

static void add_cached_ordered_driver(bigip_drivers *drivers, bigip_fixture_device *lab) {
    bigip_connection *connection = fixture_connection(lab);
    bigip_driver *tmsh = NULL, *rest = NULL, *list = NULL, *cached = NULL;
    assert(bigip_driver_tmsh(connection, &tmsh, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_rest(connection, &rest, NULL) == BIGIP_SUCCEEDED);
    bigip_connection_free(connection);

    const bigip_driver *children[] = {tmsh, rest};
    bigip_error *error = NULL;
    assert(bigip_driver_list(children, 2, UINT32_MAX, &list, &error) == BIGIP_FAILED);
    assert(list == NULL);
    expect_code(error, "bigip.c.argument");
    const bigip_driver *missing[] = {tmsh, NULL};
    assert(bigip_driver_list(missing, 2, BIGIP_LIST_ORDERED, &list, &error) == BIGIP_FAILED);
    assert(list == NULL);
    expect_code(error, "bigip.c.argument");
    assert(bigip_driver_list(children, 2, BIGIP_LIST_ORDERED, &list, NULL) == BIGIP_SUCCEEDED);
    bigip_driver_free(tmsh);
    bigip_driver_free(rest);

    assert(bigip_driver_cached(list, NULL, &cached, &error) == BIGIP_FAILED);
    assert(cached == NULL);
    expect_code(error, "bigip.c.argument");
    const bigip_cache_options cache = {.max_age_ms = 300000, .max_bytes = 1048576};
    assert(bigip_driver_cached(list, &cache, &cached, NULL) == BIGIP_SUCCEEDED);
    bigip_driver_free(list);

    char *reply = NULL;
    assert(bigip_driver_invoke(cached, NULL, "{}", NULL, &reply, &error) == BIGIP_FAILED);
    assert(reply == NULL);
    expect_code(error, "bigip.c.argument");
    assert(bigip_drivers_add(drivers, "east-a", cached, NULL) == BIGIP_SUCCEEDED);
    bigip_driver_free(cached);
    assert(bigip_drivers_invoke(drivers, NULL, "{}", NULL, &reply, &error) == BIGIP_FAILED);
    assert(reply == NULL);
    expect_code(error, "bigip.c.argument");
}

static void an_ordered_list_reads_and_writes_through_its_first_driver(bool explicit_composition) {
    bigip_fixture_device *lab = fixture();
    bigip_drivers *drivers = bigip_drivers_new();
    if (explicit_composition) {
        add_cached_ordered_driver(drivers, lab);
    } else {
        add_driver(drivers, "east-a", fixture_connection(lab), bigip_driver_tmsh);
        add_driver(drivers, "east-a", fixture_connection(lab), bigip_driver_rest);
    }
    bigip_error *error = NULL;
    bigip_driver *none = NULL;
    assert(bigip_driver_rest(NULL, &none, &error) == BIGIP_FAILED && none == NULL);
    expect_code(error, "bigip.c.argument");
    error = NULL;
    assert(bigip_drivers_add(drivers, "east-a", NULL, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.c.argument");
    bigip_adaptor *adaptor = open_drivers(drivers, NULL);
    bigip_device *device = device_of(adaptor);
    bigip_key *pool = key_of(device, "ltm/pool", POOL);

    // The first driver answers, and gives each field that it reads.
    const bigip_key *keys[] = {pool};
    bigip_load_options options = {.keys = keys, .key_count = 1};
    bigip_view *view = NULL;
    assert((explicit_composition ? bigip_device_load_kept(device, &options, 300000, &view, NULL)
                                 : bigip_device_load(device, &options, &view, NULL)) == BIGIP_SUCCEEDED);
    const bigip_observation *observation = bigip_view_get(view, pool);
    assert(strcmp(bigip_observation_source(observation), "tmsh") == 0);
    const bigip_observation *web1 = bigip_observation_part_at(observation, 0);
    const bigip_field *observed_ratio = bigip_observation_field(web1, "ratio");
    assert(observed_ratio != NULL && observed_ratio->value.type == BIGIP_DATA_INTEGER);
    assert(observed_ratio->value.integer == 2);
    const bigip_field *field = bigip_observation_field_at(observation, 0);
    assert(field != NULL);
    assert(strcmp(bigip_observation_field_source(observation, field->name), "tmsh") == 0);
    for (size_t i = 0; i < bigip_view_difference_count(view); i++) {
        const bigip_difference *difference = bigip_view_difference_at(view, i);
        assert(strcmp(difference->kept_source, "tmsh") == 0 && difference->other != NULL);
    }
    assert(bigip_view_difference_at(view, bigip_view_difference_count(view)) == NULL);
    bigip_view_free(view);

    // tmsh carries the whole change, so it is one switch and has no groups.
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(device, "ordered-1", &tx, NULL) == BIGIP_SUCCEEDED);
    set_ratio(tx, pool, WEB1, 5);
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_preview *preview = NULL;
    assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_preview_group_count(preview) == 0);
    assert(bigip_preview_group_driver(preview, 0) == NULL);
    assert(bigip_preview_group_key_at(preview, 0, 0) == NULL);
    bigip_preview_free(preview);
    assert(bigip_transaction_accept_ordered(tx, NULL) == BIGIP_SUCCEEDED);
    bigip_outcome *outcome = NULL;
    assert(bigip_transaction_commit(tx, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome) && ratio(lab, WEB1) == 5);
    // A cached view after the commit must contain the new value.
    assert((explicit_composition ? bigip_device_load_kept(device, &options, 300000, &view, NULL)
                                 : bigip_device_load(device, &options, &view, NULL)) == BIGIP_SUCCEEDED);
    web1 = bigip_observation_part_at(bigip_view_get(view, pool), 0);
    observed_ratio = bigip_observation_field(web1, "ratio");
    assert(observed_ratio != NULL && observed_ratio->value.type == BIGIP_DATA_INTEGER);
    assert(observed_ratio->value.integer == 5);
    bigip_view_free(view);
    bigip_outcome_accept_ordered(outcome);
    bigip_outcome_accept_ordered(NULL);

    bigip_outcome_free(outcome);
    bigip_transaction_free(tx);
    bigip_key_free(pool);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(lab);
}

static bigip_claims *adopt_pool(const bigip_device *device, const bigip_key *pool, const char *owner,
                                const bigip_view *expected, bigip_error **error) {
    const bigip_key *keys[] = {pool};
    const char *managed[] = {"members"};
    bigip_adoption adoption = {.owner = owner, .managed = managed, .managed_count = 1,
                               .actor = "ops", .approval = "CHG-1", .expected = expected};
    bigip_claims *claims = NULL;
    if (bigip_device_adopt(device, keys, 1, &adoption, &claims, error) != BIGIP_SUCCEEDED) {
        assert(claims == NULL);
        return NULL;
    }
    return claims;
}

static bigip_transaction *owned_change(const bigip_device *device, const bigip_key *pool, const char *owner) {
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    if (owner != NULL) assert(bigip_transaction_set_owner(tx, owner, NULL) == BIGIP_SUCCEEDED);
    set_ratio(tx, pool, WEB1, 5);
    return tx;
}

static void an_adoption_is_a_claim_that_blocks_another_owner(void) {
    bigip_fixture_device *lab = fixture();
    bigip_adaptor *adaptor = open_fixture(lab);
    bigip_device *device = device_of(adaptor);
    bigip_key *pool = key_of(device, "ltm/pool", POOL);
    const bigip_key *keys[] = {pool};

    bigip_load_options options = {.keys = keys, .key_count = 1};
    bigip_view *review = NULL;
    assert(bigip_device_load(device, &options, &review, NULL) == BIGIP_SUCCEEDED);
    bigip_claims *claims = adopt_pool(device, pool, "shop", review, NULL);
    assert(claims != NULL && bigip_claims_count(claims) == 1);
    const bigip_claim *claim = bigip_claims_at(claims, 0);
    assert(strcmp(bigip_claim_authority(claim), "east-a") == 0);
    assert(strcmp(bigip_key_kind(bigip_claim_key(claim)), "ltm/pool") == 0);
    assert(strcmp(bigip_key_name(bigip_claim_key(claim)), POOL) == 0);
    assert(strcmp(bigip_claim_owner(claim), "shop") == 0);
    assert(bigip_claim_managed_count(claim) == 1 && strcmp(bigip_claim_managed_at(claim, 0), "members") == 0);
    assert(bigip_claim_managed_at(claim, 1) == NULL);
    uint64_t revision = 0;
    assert(bigip_claim_revision(claim, &revision));
    assert(strcmp(bigip_claim_actor(claim), "ops") == 0 && strcmp(bigip_claim_approval(claim), "CHG-1") == 0);
    assert(strlen(bigip_claim_digest(claim)) > 0 && bigip_claim_at(claim) > 0);
    assert(bigip_claims_at(claims, 1) == NULL);
    bigip_claims *found = NULL;
    assert(bigip_device_claims(device, keys, 1, &found, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_claim_owner(bigip_claims_at(found, 0)), "shop") == 0);
    bigip_claims_free(found);
    bigip_claims_free(claims);
    assert(bigip_fixture_device_writes(lab) == 0);

    // A claim of another owner blocks a transaction without an owner, and one of another owner.
    const char *others[] = {NULL, "billing"};
    for (size_t i = 0; i < 2; ++i) {
        bigip_transaction *tx = owned_change(device, pool, others[i]);
        assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
        bigip_preview *preview = NULL;
        assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
        assert(!bigip_preview_ready(preview) && bigip_preview_blocker_count(preview) == 1);
        assert(strcmp(bigip_error_code(bigip_preview_blocker_at(preview, 0)), "bigip.ownership.other") == 0);
        bigip_preview_free(preview);
        bigip_outcome *outcome = NULL;
        bigip_error *error = NULL;
        assert(bigip_transaction_commit(tx, NULL, &outcome, &error) == BIGIP_FAILED && outcome == NULL);
        assert(strcmp(bigip_error_class(error), "conflict") == 0);
        expect_code(error, "bigip.ownership.other");
        bigip_transaction_free(tx);
    }
    bigip_error *error = NULL;
    assert(adopt_pool(device, pool, "billing", NULL, &error) == NULL);
    expect_code(error, "bigip.ownership.other");
    assert(bigip_fixture_device_writes(lab) == 0);

    bigip_transaction *tx = owned_change(device, pool, "shop");
    bigip_outcome *outcome = NULL;
    assert(bigip_transaction_commit(tx, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome) && ratio(lab, WEB1) == 5);
    bigip_outcome_free(outcome);
    bigip_transaction_free(tx);

    bigip_adoption ending = {.owner = "shop", .actor = "ops", .approval = "CHG-2"};
    bigip_claims *gone = NULL;
    assert(bigip_device_relinquish(device, keys, 1, &ending, &gone, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_claim_owner(bigip_claims_at(gone, 0)), "shop") == 0);
    bigip_claims_free(gone);
    assert(bigip_device_claims(device, keys, 1, &found, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_claims_count(found) == 1 && bigip_claims_at(found, 0) == NULL);
    bigip_claims_free(found);
    gone = NULL;
    assert(bigip_device_relinquish(device, keys, 1, &ending, &gone, &error) == BIGIP_FAILED && gone == NULL);
    fprintf(stderr,"%s %s %s\n",bigip_error_class(error),bigip_error_code(error),bigip_error_message(error));
    assert(strcmp(bigip_error_class(error), "not-found") == 0);
    expect_code(error, "bigip.ownership.none");

    // An adoption needs the object as the review read it.
    assert(adopt_pool(device, pool, "shop", review, &error) == NULL);
    assert(strcmp(bigip_error_class(error), "stale") == 0);
    expect_code(error, "bigip.adopt.changed");
    bigip_adoption empty = {.owner = "shop", .actor = "ops", .approval = ""};
    assert(bigip_device_adopt(device, keys, 1, &empty, &gone, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.adopt.invalid");
    bigip_key *none = key_of(device, "ltm/pool", "/P/none");
    const bigip_key *absent[] = {none};
    bigip_adoption plain = {.owner = "shop", .actor = "ops", .approval = "CHG-1"};
    assert(bigip_device_adopt(device, absent, 1, &plain, &gone, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.adopt.absent");

    bigip_key_free(none);
    bigip_view_free(review);
    bigip_key_free(pool);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(lab);
}

typedef struct {
    const bigip_fixture_device *device;
    atomic_bool drop_switch;
} estate_exchange;

static bool lose_switch_reply(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    estate_exchange *state = context;
    bool replied = bigip_fixture_device_answer(state->device, request, answer);
    if (strcmp(request->method, "PATCH") == 0 &&
        strncmp(request->target, "/mgmt/tm/transaction/", strlen("/mgmt/tm/transaction/")) == 0 &&
        atomic_exchange(&state->drop_switch, false)) {
        assert(replied);
        return false;
    }
    return replied;
}

static bigip_transaction *estate_participant(const bigip_adaptor *adaptor, const char *authority, int64_t value) {
    bigip_device *device = NULL;
    assert(bigip_adaptor_device(adaptor, authority, &device, NULL) == BIGIP_SUCCEEDED);
    bigip_key *pool = key_of(device, "ltm/pool", POOL);
    bigip_transaction *draft = NULL;
    assert(bigip_device_transaction(device, NULL, &draft, NULL) == BIGIP_SUCCEEDED);
    set_ratio(draft, pool, WEB1, value);
    bigip_key_free(pool);
    bigip_device_free(device);
    return draft;
}

static void native_workload_roles_place_estate_participants(void) {
    bigip_fixture_device *east = fixture(), *west = fixture();
    bigip_drivers *drivers = bigip_drivers_new();
    add_driver(drivers, "east-a", fixture_connection(east), bigip_driver_rest);
    add_driver(drivers, "west-a", fixture_connection(west), bigip_driver_rest);
    bigip_adaptor *adaptor = open_drivers(drivers, NULL);
    bigip_estate *estate = NULL;
    assert(bigip_estate_open(adaptor, NULL, 0, &estate, NULL) == BIGIP_SUCCEEDED);
    const char *authorities[] = {"west-a", "east-a"};
    bigip_estate_tx *stage = NULL;
    assert(bigip_estate_transaction(estate, "checkout", "fleet",
                                     authorities, 2, NULL, &stage, NULL) == BIGIP_SUCCEEDED);
    const char *document =
        "version: 1\napplication: checkout\nowner: payments\ncomponents:\n"
        "  primary: {kind: ltm/pool, role: east, name: /P/east-pool}\n"
        "  secondary: {kind: ltm/pool, role: west, name: /P/west-pool}\n";
    bigip_error *error = NULL;
    assert(bigip_estate_transaction_use_workload(stage, document, "{}", &error) == BIGIP_FAILED);
    expect_code(error, "bigip.preview.path");
    assert(bigip_estate_transaction_use_workload(stage, document,
           "{\"east\":\"east-a\",\"west\":\"west-a\"}", NULL) == BIGIP_SUCCEEDED);
    assert(bigip_fixture_device_writes(east) == 0 && bigip_fixture_device_writes(west) == 0);
    char *json = NULL;
    assert(bigip_estate_transaction_preview(stage, NULL, &json, NULL) == BIGIP_SUCCEEDED);
    const char *west_plan = strstr(json, "/P/west-pool");
    assert(west_plan && strstr(west_plan, "/P/east-pool"));
    bigip_text_free(json);
    assert(bigip_estate_transaction_commit(stage, NULL, &json, NULL) == BIGIP_SUCCEEDED);
    assert(strstr(json, "\"name\":\"east-a\"") && strstr(json, "\"name\":\"west-a\""));
    bigip_text_free(json);
    bigip_estate_transaction_free(stage);
    bigip_estate_free(estate);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(east);
    bigip_fixture_device_free(west);
}

static void a_person_ends_a_stage_that_stays_decided(void) {
    bigip_fixture_device *a = fixture(), *b = fixture();
    estate_exchange state = {.device = a};
    const bigip_exchange *exchange = bigip_exchange_new(lose_switch_reply, &state, NULL, NULL);
    assert(exchange != NULL);
    bigip_drivers *drivers = bigip_drivers_new();
    add_driver(drivers, "east-a", driver_connection(exchange), bigip_driver_rest);
    bigip_exchange_free(exchange);
    add_driver(drivers, "east-b", fixture_connection(b), bigip_driver_rest);
    bigip_adaptor *adaptor = open_drivers(drivers, NULL);
    bigip_estate *estate = NULL;
    assert(bigip_estate_open(adaptor, NULL, 0, &estate, NULL) == BIGIP_SUCCEEDED);
    const char *authorities[] = {"east-a", "east-b"};
    bigip_estate_tx *tx = NULL;
    assert(bigip_estate_transaction(estate, "close-test", "all", authorities, 2, NULL, &tx, NULL) ==
           BIGIP_SUCCEEDED);
    for (size_t i = 0; i < 2; ++i) {
        bigip_transaction *draft = estate_participant(adaptor, authorities[i], 6);
        assert(bigip_estate_transaction_use_draft(tx, draft, NULL) == BIGIP_SUCCEEDED);
        bigip_transaction_free(draft);
    }
    bigip_prepared_estate *prepared = NULL;
    assert(bigip_estate_transaction_prepare(tx, NULL, &prepared, NULL) == BIGIP_SUCCEEDED);
    const char *id = bigip_estate_transaction_id(tx);
    char *json = NULL;
    bigip_error *error = NULL;
    atomic_store(&state.drop_switch, true);
    assert(bigip_prepared_estate_commit(prepared, NULL, &json, &error) == BIGIP_FAILED &&
           json == NULL);
    assert(strcmp(bigip_error_kind(error), "in-doubt") == 0);
    bigip_error_free(error);

    /* The switch of east-a has no known result yet. */
    assert(bigip_estate_close(estate, id, "dana", "keep 6", NULL, &json, &error) == BIGIP_FAILED &&
           json == NULL);
    expect_code(error, "bigip.lock.held");
    /* This settles the run of east-a, and leaves the stage as it is. */
    bigip_run_statuses *runs = NULL;
    assert(bigip_adaptor_recover(adaptor, NULL, &runs, NULL) == BIGIP_SUCCEEDED);
    bigip_run_statuses_free(runs);
    assert(bigip_estate_status(estate, id, NULL, &json, NULL) == BIGIP_SUCCEEDED);
    assert(strstr(json, "\"state\":\"decided\"") && !strstr(json, "\"closed\""));
    bigip_text_free(json);
    assert(bigip_estate_close(estate, id, " ", "keep 6", NULL, &json, &error) == BIGIP_FAILED &&
           json == NULL);
    expect_code(error, "bigip.estate.violations");
    assert(bigip_estate_close(estate, id, NULL, "keep 6", NULL, &json, &error) == BIGIP_FAILED &&
           json == NULL);
    expect_code(error, "bigip.c.argument");
    assert(bigip_estate_close(estate, id, "dana", "keep 6", NULL, &json, NULL) == BIGIP_SUCCEEDED);
    assert(strstr(json, "\"state\":\"partial\"") && strstr(json, "\"closed\":{"));
    bigip_stages *found = NULL;
    assert(bigip_stages_parse(json, &found, NULL) == BIGIP_SUCCEEDED && found->stage_count == 1);
    bigip_text_free(json);
    assert(strcmp(found->stages[0].id, id) == 0 && found->stages[0].decided);
    assert(strcmp(found->stages[0].closed->actor, "dana") == 0 && found->stages[0].closed->at > 0);
    assert(strcmp(found->stages[0].closed->reason, "keep 6") == 0);
    bigip_stages_free(found);
    assert(ratio(a, WEB1) == 6 && ratio(b, WEB1) == 2);

    bigip_prepared_estate_free(prepared);
    bigip_estate_transaction_free(tx);
    bigip_estate_free(estate);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(a);
    bigip_fixture_device_free(b);
}

static void an_estate_stage_prepares_and_recovers_a_lost_switch(void) {
    bigip_fixture_device *a = fixture(), *b = fixture();
    estate_exchange state = {.device = a};
    const bigip_exchange *exchange = bigip_exchange_new(lose_switch_reply, &state, NULL, NULL);
    assert(exchange != NULL);
    bigip_drivers *drivers = bigip_drivers_new();
    add_driver(drivers, "east-a", driver_connection(exchange), bigip_driver_rest);
    bigip_exchange_free(exchange);
    add_driver(drivers, "east-b", fixture_connection(b), bigip_driver_rest);
    bigip_adaptor *adaptor = open_drivers(drivers, NULL);
    bigip_estate *estate = NULL;
    const char *blue = "/P/shop_blue", *green = "/P/shop_green";
    const char *wide_ip = "/P/shop.example";
    assert(bigip_fixture_device_add_wide_ip(b, wide_ip, blue, green, NULL) == BIGIP_SUCCEEDED);
    const bigip_estate_listener blue_listeners[] = {{"east-a", "/P/blue"}, {"east-b", "/P/blue"}};
    const bigip_estate_listener green_listeners[] = {{"east-a", "/P/green"}, {"east-b", "/P/green"}};
    const bigip_estate_serving_path path = {
        .name = "shop", .dns = "east-b", .wide_ip = wide_ip,
        .cohorts = {{blue, blue_listeners, 2}, {green, green_listeners, 2}},
    };
    assert(bigip_estate_open(adaptor, &path, 1, &estate, NULL) == BIGIP_SUCCEEDED);
    const char *authorities[] = {"east-a", "east-b"};
    const char *repeated[] = {"east-a", "east-a"};
    bigip_estate_tx *tx = NULL;
    bigip_error *error = NULL;
    assert(bigip_estate_transaction(estate, "stage-test", "duplicate", repeated, 2, NULL, &tx, &error)
           == BIGIP_FAILED && tx == NULL);
    expect_code(error, "bigip.c.argument");

    for (size_t stop = 0; stop <= 1; ++stop) {
        assert(bigip_estate_transaction(estate, "stage-test", stop ? "abort" : "apply",
                                          authorities, 2, "hold", &tx, NULL) == BIGIP_SUCCEEDED);
        const char *id = bigip_estate_transaction_id(tx);
        for (size_t i = 0; i < 2; ++i) {
            bigip_transaction *draft = estate_participant(adaptor, authorities[i], stop ? 8 : 6);
            assert(bigip_estate_transaction_use_draft(tx, draft, NULL) == BIGIP_SUCCEEDED);
            bigip_transaction_free(draft);
        }
        char *json = NULL;
        assert(bigip_estate_transaction_preview(tx, NULL, &json, NULL) == BIGIP_SUCCEEDED);
        assert(strstr(json, "atomic-for-traffic") && strstr(json, "east-a") && strstr(json, "east-b"));
        bigip_text_free(json);
        bigip_stage_preview *preview = NULL;
        assert(bigip_stage_preview_read(tx, NULL, &preview, NULL) == BIGIP_SUCCEEDED);
        assert(strcmp(preview->guarantee, "atomic-for-traffic") == 0 && preview->name_count == 1);
        assert(strcmp(preview->names[0], "shop") == 0 && preview->participant_count == 2);
        assert(strcmp(preview->participants[1].name, "east-b") == 0);
        assert(bigip_preview_ready(preview->participants[1].preview));
        assert(bigip_preview_change_count(preview->participants[1].preview) == 1);
        assert(preview->approval == NULL && preview->writers == NULL && preview->writer_count == 0);
        bigip_stage_preview_free(preview);
        assert(bigip_estate_transaction_cohorts(tx, NULL, &json, NULL) == BIGIP_SUCCEEDED);
        bigip_stage_paths *paths = NULL;
        assert(bigip_stage_paths_parse(json, &paths, NULL) == BIGIP_SUCCEEDED && paths->path_count == 1);
        bigip_text_free(json);
        assert(strcmp(paths->paths[0].dns, "east-b") == 0);
        assert(strcmp(paths->paths[0].live.pool, stop ? green : blue) == 0);
        assert(strcmp(paths->paths[0].idle.pool, stop ? blue : green) == 0);
        assert(strcmp(paths->paths[0].live.listeners[1].authority, "east-b") == 0);
        bigip_stage_paths_free(paths);

        bigip_prepared_estate *prepared = NULL;
        assert(bigip_estate_transaction_prepare(tx, NULL, &prepared, NULL) == BIGIP_SUCCEEDED);
        assert(strcmp(id, bigip_prepared_estate_id(prepared)) == 0);
        assert(bigip_estate_status(estate, id, NULL, &json, NULL) == BIGIP_SUCCEEDED);
        assert(strstr(json, "\"decided\":false") && strstr(json, "\"state\":\"prepared\""));
        bigip_text_free(json);

        if (stop) {
            assert(bigip_prepared_estate_stop(prepared, NULL, &json, NULL) == BIGIP_SUCCEEDED);
            assert(strstr(json, "\"state\":\"aborted\""));
            bigip_text_free(json);
            assert(ratio(a, WEB1) == 6 && ratio(b, WEB1) == 6);
        } else {
            assert(ratio(a, WEB1) == 2 && ratio(b, WEB1) == 2);
            bigip_call *cancelled = bigip_call_new(0);
            bigip_call_cancel(cancelled);
            assert(bigip_prepared_estate_commit(prepared, cancelled, &json, &error) == BIGIP_FAILED && json == NULL);
            expect_code(error, "bigip.wait.cancelled");
            bigip_call_free(cancelled);
            atomic_store(&state.drop_switch, true);
            assert(bigip_prepared_estate_commit(prepared, NULL, &json, &error) == BIGIP_FAILED && json == NULL);
            assert(strcmp(bigip_error_kind(error), "in-doubt") == 0);
            bigip_error_free(error);
            assert(ratio(a, WEB1) == 6 && ratio(b, WEB1) == 2);
            uint32_t writes = bigip_fixture_device_commits(a);
            assert(bigip_estate_recover(estate, NULL, &json, NULL) == BIGIP_SUCCEEDED);
            assert(strstr(json, "\"state\":\"committed\"") && strstr(json, "\"epoch\":2"));
            assert(strstr(json, "\"name\":\"traffic:shop\""));
            bigip_text_free(json);
            assert(ratio(b, WEB1) == 6 && bigip_fixture_device_commits(a) == writes);
        }
        assert(bigip_prepared_estate_commit(prepared, NULL, &json, &error) == BIGIP_FAILED && json == NULL);
        expect_code(error, "bigip.prepare.done");
        bigip_prepared_estate_free(prepared);
        bigip_estate_transaction_free(tx);
    }
    assert(bigip_estate_transaction(estate, "stage-test", "commit",
                                      authorities, 2, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    for (size_t i = 0; i < 2; ++i) {
        bigip_transaction *draft = estate_participant(adaptor, authorities[i], 10);
        assert(bigip_estate_transaction_use_draft(tx, draft, NULL) == BIGIP_SUCCEEDED);
        bigip_transaction_free(draft);
    }
    char *json = NULL;
    assert(bigip_estate_transaction_commit(tx, NULL, &json, NULL) == BIGIP_SUCCEEDED);
    bigip_stage_outcomes *outcomes = NULL;
    assert(bigip_stage_outcomes_parse(json, &outcomes, NULL) == BIGIP_SUCCEEDED);
    bigip_text_free(json);
    const char *switched[] = {"east-a", "east-b", "traffic:shop"};
    assert(outcomes->outcome_count == 3);
    for (size_t i = 0; i < 3; ++i) {
        assert(strcmp(outcomes->outcomes[i].name, switched[i]) == 0 && outcomes->outcomes[i].committed);
    }
    bigip_stage_outcomes_free(outcomes);
    assert(ratio(a, WEB1) == 10 && ratio(b, WEB1) == 10);
    bigip_estate_transaction_free(tx);
    bigip_estate_free(estate);
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(a);
    bigip_fixture_device_free(b);
}

typedef struct {
    pthread_t main;
    bool caller_thread;
    bigip_estate_tx *transaction;
    bigip_call *cancel;
    atomic_uint checks;
    atomic_uint releases;
} stage_rule_state;

static bool reject_stage(void *context, const char *authority, const bigip_preview *preview,
                         bigip_estate_rule_answer *answer) {
    stage_rule_state *state = context;
    ++state->checks;
    assert((pthread_equal(state->main, pthread_self()) != 0) == state->caller_thread);
    assert(strcmp(authority, "east-a") == 0);
    assert(bigip_preview_ready(preview) && bigip_preview_change_count(preview) == 1);
    char *nested = NULL;
    bigip_error *error = NULL;
    assert(bigip_estate_transaction_preview(state->transaction, NULL, &nested, &error)
           == BIGIP_FAILED && nested == NULL);
    expect_code(error, "bigip.transaction.busy");
    assert(bigip_estate_rule_answer_reason(answer, "change window closed"));
    if (state->cancel != NULL) {
        bigip_call_cancel(state->cancel);
        return true;
    }
    return false;
}

static void release_stage_rule(void *context) {
    stage_rule_state *state = context;
    ++state->releases;
}

static void estate_rules_run_before_any_prepare_write(void) {
    bigip_fixture_device *lab = fixture();
    bigip_adaptor *adaptor = open_fixture(lab);
    bigip_estate_rule *rule = NULL;
    bigip_error *error = NULL;
    const struct {
        const char *name;
        bigip_estate_rule_function check;
    } refused[] = {{"", reject_stage}, {NULL, reject_stage}, {"\xff", reject_stage}, {"no callback", NULL}};
    for (size_t i = 0; i < sizeof refused / sizeof *refused; ++i) {
        stage_rule_state failed = {0};
        assert(bigip_estate_rule_new(refused[i].name, true, refused[i].check, &failed, release_stage_rule,
                                     &rule, &error) == BIGIP_FAILED);
        assert(rule == NULL && failed.releases == 1 && failed.checks == 0);
        expect_code(error, "bigip.c.argument");
        error = NULL;
    }
    stage_rule_state unused = {0};
    assert(bigip_estate_rule_new("no output", true, reject_stage, &unused, release_stage_rule, NULL, &error)
           == BIGIP_SUCCEEDED && error == NULL && unused.releases == 1);

    for (unsigned caller = 0; caller <= 1; ++caller) {
        stage_rule_state state = {.main = pthread_self(), .caller_thread = caller != 0};
        assert(bigip_estate_rule_new("approved window", state.caller_thread, reject_stage,
                                       &state, release_stage_rule, &rule, NULL) == BIGIP_SUCCEEDED);
        bigip_estate *estate = NULL;
        const bigip_estate_rule *duplicates[] = {rule, rule};
        assert(bigip_estate_open_with_rules(adaptor, NULL, 0, duplicates, 2, &estate, &error)
               == BIGIP_FAILED && estate == NULL);
        expect_code(error, "bigip.c.argument");
        assert(state.releases == 0);

        const bigip_estate_rule *rules[] = {rule};
        assert(bigip_estate_open_with_rules(adaptor, NULL, 0, rules, 1, &estate, NULL) == BIGIP_SUCCEEDED);
        const char *authorities[] = {"east-a"};
        bigip_estate_tx *tx = NULL;
        assert(bigip_estate_transaction(estate, "stage-rule", caller ? "caller" : "worker",
                                          authorities, 1, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
        state.transaction = tx;
        bigip_estate_rule_free(rule);
        bigip_estate_free(estate);
        assert(state.releases == 0);

        bigip_transaction *draft = estate_participant(adaptor, "east-a", 7);
        assert(bigip_estate_transaction_use_draft(tx, draft, NULL) == BIGIP_SUCCEEDED);
        bigip_transaction_free(draft);
        bigip_call *call = bigip_call_new(0);
        bigip_prepared_estate *prepared = NULL;
        assert(bigip_estate_transaction_prepare(tx, call, &prepared, &error) == BIGIP_FAILED && prepared == NULL);
        assert(strstr(bigip_error_message(error), "approved window on east-a: change window closed"));
        expect_code(error, "bigip.estate.violations");
        assert(state.checks == 1);
        state.cancel = call;
        assert(bigip_estate_transaction_prepare(tx, call, &prepared, &error) == BIGIP_FAILED && prepared == NULL);
        expect_code(error, "bigip.wait.cancelled");
        bigip_estate_transaction_free(tx);
        // A worker may still be leaving the callback when the cancelled wait ends.
        const struct timespec pause = {0, 1000000L};
        for (unsigned i = 0; state.releases == 0 && i < 2000; ++i) nanosleep(&pause, NULL);
        assert(state.checks == 2 && state.releases == 1);
        assert(bigip_fixture_device_writes(lab) == 0);
        bigip_call_free(call);
    }
    bigip_adaptor_free(adaptor);
    bigip_fixture_device_free(lab);
}

static bool read_statistics(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    const char *reply;
    if (strcmp(request->target, "/mgmt/tm/ltm/virtual/~P~service?expandSubcollections=true") == 0) {
        assert(strcmp(request->method, "GET") == 0);
        reply = "{\"fullPath\":\"/P/service\",\"generation\":9,\"description\":\"configuration\"}";
    } else if (strcmp(request->target, "/mgmt/tm/auth/user/stat-reader") == 0) {
        assert(strcmp(request->method, "GET") == 0);
        reply = "{\"partitionAccess\":[{\"name\":\"all-partitions\",\"role\":\"admin\"}]}";
    } else {
        assert(strcmp(request->target, "/mgmt/tm/util/bash") == 0 && strcmp(request->method, "POST") == 0);
        ++*(unsigned *)context;
        reply = "{\"kind\":\"tm:util:bash:runstate\",\"commandResult\":"
                "\"name,clientside.pkts_in,clientside.pkts_out\\n/P/service,9007199254740993,bad\\n/P/unseen,1,2\\n__bigip_shell_status=0\\n\"}";
    }
    return bigip_rest_answer_set_status(answer, 200)
        && bigip_rest_answer_add_header(answer, "Content-Type", "application/json")
        && bigip_rest_answer_add_body(answer, reply, strlen(reply));
}

static void the_statistics_facet_preserves_counts_and_diagnostics(void) {
    unsigned shell_calls = 0;
    const bigip_exchange *exchange = bigip_exchange_new(read_statistics, &shell_calls, NULL, NULL);
    assert(exchange != NULL);
    bigip_connection *connection = driver_connection(exchange);
    bigip_connection *login = NULL, *shell = NULL;
    assert(bigip_connection_with_account(connection, "stat-reader", &login, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_connection_shell_over_rest(login, &shell, NULL) == BIGIP_SUCCEEDED);
    bigip_drivers *drivers = bigip_drivers_new();
    add_driver(drivers, "east-a", shell, bigip_driver_tmctl);
    add_driver(drivers, "east-a", login, bigip_driver_rest);
    add_driver(drivers, "east-b", connection, bigip_driver_rest);
    bigip_exchange_free(exchange);
    bigip_adaptor *adaptor = open_drivers(drivers, NULL);
    bigip_device *device = device_of(adaptor), *other = NULL;
    assert(bigip_adaptor_device(adaptor, "east-b", &other, NULL) == BIGIP_SUCCEEDED);
    bigip_key *key = key_of(device, "ltm/virtual", "/P/service");
    const bigip_key *keys[] = {key};
    const bigip_load_options options = {.keys = keys, .key_count = 1};
    bigip_view *view = NULL;
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);
    assert(shell_calls == 0);

    bigip_error *error = NULL;
    char *json = NULL;
    assert(bigip_device_statistics(other, view, "ltm/virtual", NULL, &json, &error) == BIGIP_FAILED);
    assert(json == NULL && shell_calls == 0);
    expect_code(error, "bigip.key.invalid");
    assert(bigip_device_statistics(device, view, "ltm/virtual", NULL, &json, NULL) == BIGIP_SUCCEEDED);
    assert(strstr(json, "\"source\":\"tmctl\"") && strstr(json, "9007199254740993"));
    assert(strstr(json, "\"time_unix_ns\":null") && strstr(json, "\"epoch\":null"));
    assert(strstr(json, "\"unjoined\":") && strstr(json, "/P/unseen"));
    assert(strstr(json, "\"text\":\"bad\"") && shell_calls == 1);
    bigip_statistics *statistics = NULL;
    assert(bigip_statistics_parse(json, &statistics, NULL) == BIGIP_SUCCEEDED);
    bigip_text_free(json);
    const bigip_statistics_sample *sample = &statistics->samples[0];
    assert(strcmp(sample->source, "tmctl") == 0 && !sample->has_time && sample->epoch == NULL);
    bool exact = false;
    for (size_t i = 0; i < sample->value_count; ++i) {
        const bigip_data *value = &sample->values[i].value;
        exact = exact || (value->type == BIGIP_DATA_INTEGER && value->integer == 9007199254740993);
    }
    assert(exact && statistics->unjoined_count > 0 && statistics->unjoined[0].match_count == 0);
    assert(strcmp(statistics->refused[0].text, "bad") == 0);
    bigip_statistics_free(statistics);

    bigip_view_free(view);
    bigip_key_free(key);
    bigip_device_free(other);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
}

static bool read_persistence_count(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    assert(strcmp(request->target, "/mgmt/tm/util/bash") == 0 && strcmp(request->method, "POST") == 0);
    char body[2048];
    assert(request->body.length < sizeof(body));
    memcpy(body, request->body.data, request->body.length);
    body[request->body.length] = '\0';
    const char *output;
    if (strstr(body, "show sys version")) {
        output = "Sys::Version\\nMain Package\\n  Version  21.1.0.4\\n  Build    0.0.3\\n";
    } else if (strstr(body, "list /cm device recursive self-device base-mac")) {
        output = "cm device /Common/a {\\n self-device true\\n base-mac 02:00:00:00:00:01\\n}\\n";
    } else {
        const char *command = "show ltm persistence persist-records client-addr 192.0.2.10%0";
        assert(strstr(body, command) != NULL);
        ++*(unsigned *)context;
        output = "Sys::Persistent Connections\\nTotal records returned: 0\\n";
    }
    char response[400];
    int length = snprintf(response, sizeof(response),
                          "{\"kind\":\"tm:util:bash:runstate\",\"commandResult\":\"%s\\n__bigip_shell_status=0\\n\"}", output);
    assert(length > 0 && (size_t)length < sizeof(response));
    return bigip_rest_answer_set_status(answer, 200)
        && bigip_rest_answer_add_header(answer, "Content-Type", "application/json")
        && bigip_rest_answer_add_body(answer, response, (size_t)length);
}

static void a_persistence_count_is_scoped_to_the_verified_device(void) {
    unsigned reads = 0;
    const bigip_exchange *exchange = bigip_exchange_new(read_persistence_count, &reads, NULL, NULL);
    assert(exchange != NULL);
    bigip_exchange_set_verifies_tls(exchange, true);
    bigip_connection *connection = driver_connection(exchange);
    bigip_connection *shell = NULL;
    assert(bigip_connection_shell_over_rest(connection, &shell, NULL) == BIGIP_SUCCEEDED);
    bigip_drivers *drivers = bigip_drivers_new();
    add_driver(drivers, "east-a", shell, bigip_driver_tmsh);
    bigip_adaptor *adaptor = open_drivers(drivers, NULL);
    bigip_device *device = device_of(adaptor);
    const char *query = "{\"by\":\"client\",\"address\":{\"ip\":\"192.0.2.10\",\"route_domain\":0}}";
    char *json = NULL;
    assert(bigip_device_persistence_count(device, query, NULL, &json, NULL) == BIGIP_SUCCEEDED);
    assert(strstr(json, "\"records\":0") && strstr(json, "baseMac:02:00:00:00:00:01"));
    assert(strstr(json, "\"route_domain\":0") && reads == 1);
    bigip_text_free(json);
    bigip_persistence_query typed = {
        .by = BIGIP_PERSISTENCE_CLIENT, .family = 4, .ip_bytes = {192, 0, 2, 10},
        .has_route_domain = true,
    };
    bigip_persistence_count *count = NULL;
    assert(bigip_device_read_persistence_count(device, &typed, NULL, &count, NULL) == BIGIP_SUCCEEDED);
    bigip_persistence_info info;
    assert(count && bigip_persistence_count_info(count, &info));
    const char member[] = "baseMac:02:00:00:00:00:01";
    assert(info.device.member.length == sizeof member - 1);
    assert(memcmp(info.device.member.data, member, sizeof member - 1) == 0);
    assert(info.records == 0 && info.read_started_seconds > 0 && info.read_started_nanoseconds < 1000000000);
    assert(!bigip_persistence_count_info(count, NULL) && !bigip_persistence_count_info(NULL, &info));

    bigip_error *error = NULL;
    bigip_persistence_count *failed = count;
    typed.port = 443; /* Invalid on a client selector. */
    assert(bigip_device_read_persistence_count(device, &typed, NULL, &failed, &error) == BIGIP_FAILED);
    assert(failed == NULL && reads == 2);
    expect_code(error, "bigip.c.argument");
    bigip_persistence_count_free(count);
    bigip_persistence_count_free(NULL);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_connection_free(connection);
    bigip_exchange_free(exchange);
}

/* The fixture device, and the member that a raw read checks before and after. */
static bool send_with_identity(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    static const char member[] = "{\"items\":[{\"selfDevice\":true,\"machineId\":\"lab\"}]}";
    if (strncmp(request->target, "/mgmt/tm/cm/device", 18) != 0) return send_request(context, request, answer);
    ++((driver_state *)context)->calls;
    return bigip_rest_answer_set_status(answer, 200) &&
           bigip_rest_answer_add_body(answer, (const uint8_t *)member, sizeof member - 1);
}

typedef struct {
    const bigip_fixture_device *lab;
    bigip_device *device;
    const bigip_key *pool;
    unsigned nested, releases;
} reentrant_state;

static bool load_again(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    reentrant_state *state = context;
    if (state->device != NULL && state->nested++ == 0) {
        bigip_view *view = NULL;
        const bigip_load_options options = {.keys = &state->pool, .key_count = 1};
        assert(bigip_device_load(state->device, &options, &view, NULL) == BIGIP_SUCCEEDED);
        assert(bigip_view_count(view) == 1);
        bigip_view_free(view);
    }
    return bigip_fixture_device_answer(state->lab, request, answer);
}

static void release_state(void *context) { ++((reentrant_state *)context)->releases; }

static void an_exchange_can_load_from_the_device_that_calls_it(void) {
    bigip_fixture_device *lab = fixture();
    reentrant_state state = {.lab = lab};
    const bigip_exchange *exchange = bigip_exchange_new(load_again, &state, release_state, NULL);
    bigip_drivers *drivers = bigip_drivers_new();
    bigip_connection *connection = driver_connection(exchange);
    add_driver(drivers, "east-a", connection, bigip_driver_rest);
    bigip_exchange_free(exchange);
    bigip_adaptor *adaptor = open_drivers(drivers, NULL);
    bigip_device *device = device_of(adaptor);
    bigip_key *pool = key_of(device, "ltm/pool", POOL);
    state.pool = pool;
    state.device = device;
    bigip_view *view = NULL;
    const bigip_load_options options = {.keys = &state.pool, .key_count = 1};
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_view_count(view) == 1 && state.nested > 1);

    // The library releases the context one time, after the last handle that can call it.
    bigip_view_free(view);
    bigip_key_free(pool);
    bigip_adaptor_free(adaptor);
    assert(state.releases == 0);
    bigip_device_free(device);
    assert(state.releases == 1);
    bigip_fixture_device_free(lab);
}

#define ID(authority, kind, name) \
    "{\"authority\":\"" authority "\",\"kind\":\"" kind "\",\"name\":\"/Common/" name "\"}"
#define OBJECT(id, desired, requires) "{\"id\":" id ",\"desired\":" desired ",\"requires\":[" requires "]}"
#define MONITOR ID("east", "ltm/monitor/tcp", "web")
#define POOL ID("east", "ltm/pool", "web")
#define LISTENER ID("east", "ltm/virtual", "web")
#define DNS_MEMBER ID("dns", "gtm/server/virtual-servers", "web")
#define DNS_POOL ID("dns", "gtm/pool/a", "web")
#define WIDE_IP ID("dns", "gtm/wideip/a", "web.example.net")

static void a_driver_runs_raw_operations_without_an_adaptor(void) {
    static const char inspect[] =
        "{\"version\":1,\"operation\":\"rest_inspect\",\"input\":"
        "{\"method\":\"GET\",\"route\":\"/mgmt/tm/sys/version\"}}";
    bigip_fixture_device *lab = fixture();
    driver_state state = {.device = lab};
    const bigip_exchange *exchange = bigip_exchange_new(send_with_identity, &state, NULL, NULL);
    bigip_connection *connection = driver_connection(exchange);
    bigip_driver *rest = NULL, *tmsh = NULL, *archive = NULL;
    assert(bigip_driver_rest(connection, &rest, NULL) == BIGIP_SUCCEEDED);
    char *reply = NULL;
    bigip_error *error = NULL;
    assert(bigip_driver_invoke(rest, NULL, inspect, NULL, &reply, &error) == BIGIP_SUCCEEDED);
    assert(strstr(reply, "\"status\":200") != NULL && state.calls > 0);
    bigip_text_free(reply);

    // A call that ended sends nothing, and an error of the operation is in the reply.
    const int sent = state.calls;
    bigip_call *done = bigip_call_new(0);
    bigip_call_cancel(done);
    assert(bigip_driver_invoke(rest, NULL, inspect, done, &reply, &error) == BIGIP_FAILED && reply == NULL);
    expect_code(error, "bigip.wait.cancelled");
    bigip_call_free(done);
    assert(bigip_driver_invoke(rest, NULL, "{}", NULL, &reply, NULL) == BIGIP_SUCCEEDED);
    assert(strstr(reply, "bigip.protocol.invalid-request") != NULL && state.calls == sent);
    bigip_text_free(reply);

    // The tmsh driver has only the tmsh operations, and an archive has none.
    bigip_connection *login = NULL, *shell = NULL;
    assert(bigip_connection_with_account(connection, "reader", &login, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_connection_shell_over_rest(login, &shell, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_tmsh(shell, &tmsh, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_invoke(tmsh, NULL, inspect, NULL, &reply, NULL) == BIGIP_SUCCEEDED);
    assert(strstr(reply, "is not a raw tmsh operation") != NULL && state.calls == sent);
    bigip_text_free(reply);
    bigip_connection *file = NULL;
    assert(bigip_connection_file("absent.scf", &file, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_archive(file, &archive, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_invoke(archive, NULL, inspect, NULL, &reply, &error) == BIGIP_FAILED);
    bigip_error_free(error);

    // An operation with no device needs no driver.
    assert(bigip_driver_invoke(NULL, NULL,
                               "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}",
                               NULL, &reply, NULL) == BIGIP_SUCCEEDED);
    assert(strstr(reply, "/Common/tcp") != NULL);
    bigip_text_free(reply);

    // A connected estate has one driver for each authority, and only reads.
    static const char estate[] =
        "{\"version\":1,\"operation\":\"estate_preview_drivers\",\"input\":{\"manifest\":{"
        "\"application\":\"shop\",\"revision\":\"1\",\"authorities\":{"
        "\"east\":{\"kind\":\"ltm\",\"writer\":\"east\",\"members\":[\"east\"]},"
        "\"dns\":{\"kind\":\"dns\",\"writer\":\"dns\",\"members\":[\"dns\"]}},"
        "\"sites\":[{\"name\":\"east\",\"listener\":" LISTENER ",\"dns_member\":" DNS_MEMBER "}],"
        "\"publication\":" WIDE_IP ",\"objects\":["
        OBJECT(MONITOR, "{\"interval\":5,\"timeout\":16}", "") ","
        OBJECT(POOL, "{\"members\":[\"192.0.2.20:80\"],\"monitor_policy\":"
                     "{\"mode\":\"all_of\",\"monitors\":[\"/Common/web\"]}}", MONITOR) ","
        OBJECT(LISTENER, "{\"destination\":\"192.0.2.10:443\",\"pool\":\"/Common/web\"}", POOL) ","
        OBJECT(DNS_MEMBER, "{\"destination\":\"192.0.2.10:443\"}", LISTENER) ","
        OBJECT(DNS_POOL, "{\"record_type\":\"A\"}", DNS_MEMBER) ","
        OBJECT(WIDE_IP, "{\"record_type\":\"A\"}", DNS_POOL) "]}}}";
    bigip_drivers *drivers = bigip_drivers_new();
    assert(bigip_drivers_add(drivers, "east", archive, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_drivers_add(drivers, "dns", archive, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_drivers_invoke(drivers, NULL, estate, NULL, &reply, &error) == BIGIP_SUCCEEDED);
    assert(strstr(reply, "\"diagnostics\":") != NULL);
    bigip_text_free(reply);
    assert(bigip_drivers_add(drivers, "east", rest, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_drivers_invoke(drivers, NULL, estate, NULL, &reply, &error) == BIGIP_FAILED && reply == NULL);
    assert(strstr(bigip_error_message(error), "one driver for each authority") != NULL);
    bigip_error_free(error);
    bigip_drivers_free(drivers);

    bigip_driver_free(archive);
    bigip_driver_free(tmsh);
    bigip_driver_free(rest);
    bigip_connection_free(file);
    bigip_connection_free(shell);
    bigip_connection_free(login);
    bigip_connection_free(connection);
    bigip_exchange_free(exchange);
    bigip_fixture_device_free(lab);
}

static void private_authorities_need_a_certificate_and_verification(void) {
    const bigip_tls_options refused[] = {
        {.ca_pem = "no certificate"},
        {.ca_file = "missing.pem"},
        {.ca_file = "missing.pem", .ca_pem = "no certificate"},
        {.insecure_skip_verify = true, .ca_pem = "no certificate"},
    };
    bigip_connection *connection = NULL;
    for (size_t i = 0; i < sizeof refused / sizeof *refused; ++i) {
        bigip_error *error = NULL;
        assert(bigip_connection_https("bigip.example", "admin", &refused[i], &connection, &error) == BIGIP_FAILED);
        assert(connection == NULL);
        expect_code(error, "bigip.connection.ca");
    }
    assert(bigip_connection_https("bigip.example", "admin", NULL, &connection, NULL) == BIGIP_SUCCEEDED);
    bigip_connection_free(connection);
}

static void the_library_refuses_headers_of_another_version(void) {
    bigip_error *error = NULL;
    assert(bigip_abi_version() == BIGIP_ABI_VERSION);
    assert(bigip_abi_check(BIGIP_ABI_VERSION, &error) == BIGIP_SUCCEEDED && error == NULL);
    assert(bigip_abi_check(BIGIP_ABI_VERSION + 1, NULL) == BIGIP_FAILED);
    assert(bigip_abi_check(BIGIP_ABI_VERSION + 1, &error) == BIGIP_FAILED);
    assert(strcmp(bigip_error_class(error), "unsupported") == 0);
    expect_code(error, "bigip.abi.version");
}

static void an_estate_load_has_a_result_for_each_device(void) {
    bigip_connection *file = NULL;
    assert(bigip_connection_file("fixtures/tls-path/backup.ucs", &file, NULL) == BIGIP_SUCCEEDED);
    bigip_driver *driver = NULL;
    assert(bigip_driver_of(file, &driver, NULL) == BIGIP_SUCCEEDED);
    bigip_connection *missing = NULL;
    assert(bigip_connection_file("fixtures/no-such-file.ucs", &missing, NULL) == BIGIP_SUCCEEDED);
    bigip_driver *bad = NULL;
    assert(bigip_driver_of(missing, &bad, NULL) == BIGIP_SUCCEEDED);
    bigip_drivers *drivers = bigip_drivers_new();
    assert(bigip_drivers_add(drivers, "east", driver, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_drivers_add(drivers, "west", bad, NULL) == BIGIP_SUCCEEDED);
    bigip_providers *providers = bigip_providers_in_memory();
    bigip_adaptor *adaptor = NULL;
    assert(bigip_adaptor_open(drivers, providers, NULL, &adaptor, NULL) == BIGIP_SUCCEEDED);
    bigip_estate *estate = NULL;
    assert(bigip_estate_open(adaptor, NULL, 0, &estate, NULL) == BIGIP_SUCCEEDED);

    const char *const kinds[] = {"ltm/virtual", "sys/file/ssl-cert"};
    const bigip_load_options options = {.kinds = kinds, .kind_count = 2, .partial = true};
    bigip_estate_views *views = NULL;
    assert(bigip_estate_load(estate, &options, &views, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_estate_views_count(views) == 2);
    assert(strcmp(bigip_estate_views_authority_at(views, 0), "east") == 0);
    bigip_view *view = bigip_estate_views_take(views, 0);
    assert(view != NULL && bigip_estate_views_take(views, 0) == NULL);
    assert(bigip_estate_views_error_at(views, 0) == NULL);
    assert(bigip_estate_views_take(views, 1) == NULL);
    assert(bigip_estate_views_error_at(views, 1) != NULL);
    bigip_estate_views_free(views);
    assert(bigip_view_refused_count(view) == 0 && bigip_view_refused_at(view, 0) == NULL);
    assert(bigip_view_check_kind(view, "sys/file/ssl-cert", NULL) == BIGIP_SUCCEEDED);
    bigip_view_free(view);

    bigip_device *device = NULL;
    assert(bigip_adaptor_device(adaptor, "east", &device, NULL) == BIGIP_SUCCEEDED);
    char *json = NULL;
    assert(bigip_device_access(device, NULL, &json, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(json, "null") == 0);
    bigip_text_free(json);
    bigip_error *error = NULL;
    assert(bigip_device_identity(device, NULL, &json, &error) == BIGIP_FAILED);
    bigip_error_free(error);
    assert(bigip_device_persistence_count(device, "{}", NULL, &json, &error) == BIGIP_FAILED);
    assert(json == NULL && strcmp(bigip_error_code(error), "bigip.c.argument") == 0);
    bigip_error_free(error);
    const char *scope = "{\"by\":\"client\",\"address\":{\"ip\":\"192.0.2.10\"}}";
    assert(bigip_device_persistence_count(device, scope, NULL, &json, &error) == BIGIP_FAILED);
    assert(json == NULL && strcmp(bigip_error_code(error), "bigip.connection.carrier") == 0);
    bigip_error_free(error);

    bigip_device_free(device);
    bigip_estate_free(estate);
    bigip_adaptor_free(adaptor);
    bigip_providers_free(providers);
    bigip_drivers_free(drivers);
    bigip_driver_free(driver);
    bigip_driver_free(bad);
    bigip_connection_free(file);
    bigip_connection_free(missing);
}

static void links_go_from_a_virtual_server_to_a_certificate_and_back(void) {
    static const char text[] =
        "sys file ssl-cert /Shop/shop.crt {\n"
        "    revision 1\n"
        "}\n"
        "sys file ssl-key /Shop/shop.key {\n"
        "    revision 1\n"
        "}\n"
        "ltm profile client-ssl /Shop/tls {\n"
        "    cert-key-chain {\n"
        "        shop {\n"
        "            cert /Shop/shop.crt\n"
        "            key /Shop/shop.key\n"
        "        }\n"
        "    }\n"
        "}\n"
        "ltm virtual /Shop/web {\n"
        "    destination /Shop/192.0.2.10:443\n"
        "    profiles {\n"
        "        /Common/tcp { }\n"
        "        /Shop/tls {\n"
        "            context clientside\n"
        "        }\n"
        "    }\n"
        "}\n";
    bigip_connection *file = NULL;
    bigip_driver *driver = NULL;
    bigip_adaptor *adaptor = NULL;
    bigip_device *device = NULL;
    const bigip_bytes bytes = {(const uint8_t *)text, sizeof text - 1};
    assert(bigip_connection_bytes("saved.scf", bytes, &file, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_archive_with_options(file, "scf", NULL, &driver, NULL) == BIGIP_SUCCEEDED);
    bigip_drivers *drivers = bigip_drivers_new();
    assert(bigip_drivers_add(drivers, "saved", driver, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_adaptor_open(drivers, NULL, NULL, &adaptor, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_adaptor_device(adaptor, "saved", &device, NULL) == BIGIP_SUCCEEDED);
    static const char *const kinds[] = {"ltm/virtual"};
    static const char *const follow[] = {"profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"};
    const bigip_load_options options = {.kinds = kinds, .kind_count = 1, .follow = follow, .follow_count = 2};
    bigip_view *view = NULL;
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);

    // The load followed only the client SSL profiles, so the link to the TCP profile has an error.
    bigip_key *server = NULL, *profile = NULL, *entry = NULL;
    bigip_links *links = NULL, *certificate = NULL, *key = NULL;
    assert(bigip_device_key(device, "ltm/virtual", "/Shop/web", &server, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_view_links(view, server, "profiles", "profile", NULL, &links, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_links_count(links) == 2 && strcmp(bigip_links_name_at(links, 0), "/Common/tcp") == 0);
    assert(bigip_links_key_at(links, 0) == NULL);
    assert(strcmp(bigip_error_code(bigip_links_error_at(links, 0)), "bigip.view.not-loaded") == 0);
    bigip_links_free(links);
    const char *const client = "ltm/profile/client-ssl";
    assert(bigip_view_links(view, server, "profiles", "profile", client, &links, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_links_count(links) == 1 && bigip_links_error_at(links, 0) == NULL);
    profile = bigip_key_copy(bigip_links_key_at(links, 0));
    bigip_links_free(links);
    assert(strcmp(bigip_key_name(profile), "/Shop/tls") == 0);

    assert(bigip_key_part(profile, "ltm/profile/client-ssl/cert-key-chain", "shop", &entry, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_view_links(view, entry, "cert", NULL, NULL, &certificate, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_view_links(view, entry, "key", NULL, NULL, &key, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_links_count(certificate) == 1 && bigip_links_count(key) == 1);

    // The way back gives the entry that uses the certificate.
    const bigip_key *shop = bigip_links_key_at(certificate, 0);
    assert(bigip_view_users(view, shop, &links, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_links_count(links) == 1 && strcmp(bigip_links_field_at(links, 0), "cert") == 0);
    const bigip_key *owner = bigip_key_parent(bigip_links_key_at(links, 0));
    assert(strcmp(bigip_key_name(owner), "/Shop/tls") == 0);
    bigip_links_free(links);

    // An SCF has no certificate file, so the serial number and the comparison are errors.
    bigip_error *error = NULL;
    bool pair = true;
    assert(bigip_view_check_field(view, entry, "cert", NULL) == BIGIP_SUCCEEDED);
    assert(bigip_view_check_field(view, shop, "serial-number", &error) == BIGIP_FAILED);
    expect_code(error, "bigip.view.not-provided");
    assert(bigip_view_is_pair(view, shop, view, bigip_links_key_at(key, 0), &pair, &error) == BIGIP_FAILED);
    assert(!pair);
    expect_code(error, "bigip.view.not-provided");
    assert(bigip_view_check_kind(view, "ltm/virtual", NULL) == BIGIP_SUCCEEDED);

    bigip_links_free(certificate);
    bigip_links_free(key);
    bigip_key_free(server);
    bigip_key_free(profile);
    bigip_key_free(entry);
    bigip_view_free(view);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_drivers_free(drivers);
    bigip_driver_free(driver);
    bigip_connection_free(file);
}

/* Adds a file to an archive in the tar format, and gives the new length. */
static size_t tar_file(uint8_t *tar, size_t used, const char *path, const char *text) {
    char *const header = (char *)tar + used;
    const size_t length = strlen(text);
    unsigned sum = 0;
    snprintf(header, 100, "%s", path);
    snprintf(header + 100, 8, "0000644");
    snprintf(header + 124, 12, "%011o", (unsigned)length);
    memset(header + 148, ' ', 8);
    header[156] = '0';
    memcpy(header + 257, "ustar\00000", 8);
    for (size_t i = 0; i < 512; i++) {
        sum += (uint8_t)header[i];
    }
    snprintf(header + 148, 8, "%06o", sum);
    memcpy(header + 512, text, length);
    return used + 512 + (length + 511) / 512 * 512;
}

/* Puts a tar in one gzip block without compression, and gives the length. */
static size_t gzip_of(const uint8_t *tar, uint16_t length, uint8_t *gzip) {
    static const uint8_t start[] = {0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255, 1};
    uint32_t sum = UINT32_MAX;
    for (size_t i = 0; i < length; i++) {
        sum ^= tar[i];
        for (int bit = 0; bit < 8; bit++) {
            sum = sum >> 1 ^ (sum & 1 ? 0xedb88320 : 0);
        }
    }
    sum = ~sum;
    memcpy(gzip, start, sizeof start);
    size_t used = sizeof start;
    for (int i = 0; i < 4; i++) {
        gzip[used++] = (uint8_t)((i < 2 ? length : ~length) >> 8 * (i % 2));
    }
    memcpy(gzip + used, tar, length);
    used += length;
    for (int i = 0; i < 8; i++) {
        gzip[used++] = (uint8_t)((i < 4 ? sum : length) >> 8 * (i % 4));
    }
    return used;
}

static bigip_variable *variable_of(const bigip_device *device, const bigip_view *view,
                                   const char *name, bool initial) {
    bigip_key *key = NULL;
    bigip_variable *variable = NULL;
    assert(bigip_device_key(device, "sys/db", name, &key, NULL) == BIGIP_SUCCEEDED);
    assert((initial ? bigip_view_variable_default : bigip_view_variable)(view, key, &variable, NULL) ==
           BIGIP_SUCCEEDED);
    bigip_key_free(key);
    return variable;
}

static void a_database_variable_has_its_own_type(void) {
    static const char variables[] =
        "[Lab.Switch]\ndefault=disable\ntype=enum\nenum=|enable|disable|\nvalue=enable\n"
        "[Lab.Color]\ndefault=blue\ntype=enum\nenum=|green|blue|\nvalue=green\n"
        "[Lab.Count]\ndefault=-1\ntype=integer\nmin=-1\nmax=16\nvalue=17\n"
        "[Lab.Large]\ndefault=18446744073709551615\ntype=unsigned_integer\nvalue=7\n"
        "[Lab.Address]\ndefault=<null>\ntype=ipaddress\nvalue=192.0.2.1%2\n"
        "[Lab.Password]\ndefault=<null>\ntype=string\nvalue=hunter2\n";
    static uint8_t tar[8192], gzip[8300];
    size_t length = tar_file(tar, 0, "config/ucs_version", "Product: BIG-IP\nVersion: 21.1.0.4\n");
    length = tar_file(tar, length, "config/bigip.conf", "ltm pool /Common/p { }\n");
    length = tar_file(tar, length, "config/BigDB.dat", variables);
    const bigip_bytes bytes = {gzip, gzip_of(tar, (uint16_t)(length + 1024), gzip)};
    bigip_connection *file = NULL;
    bigip_driver *driver = NULL;
    bigip_adaptor *adaptor = NULL;
    bigip_device *device = NULL;
    bigip_view *view = NULL;
    assert(bigip_connection_bytes("saved.ucs", bytes, &file, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_archive_with_options(file, "ucs", NULL, &driver, NULL) == BIGIP_SUCCEEDED);
    bigip_drivers *drivers = bigip_drivers_new();
    assert(bigip_drivers_add(drivers, "saved", driver, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_adaptor_open(drivers, NULL, NULL, &adaptor, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_adaptor_device(adaptor, "saved", &device, NULL) == BIGIP_SUCCEEDED);
    const char *const kinds[] = {"sys/db"};
    const bigip_load_options options = {.kinds = kinds, .kind_count = 1};
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);

    bigip_variable *found = variable_of(device, view, "lab.switch", false);
    const bigip_variable_value *value = bigip_variable_get(found);
    assert(value->type == BIGIP_VARIABLE_FLAG && value->flag && strcmp(value->text, "enable") == 0);
    bigip_variable_free(found);

    found = variable_of(device, view, "lab.color", false);
    value = bigip_variable_get(found);
    const bigip_variable_range *range = bigip_variable_permits(found);
    assert(value->type == BIGIP_VARIABLE_WORD && strcmp(value->text, "green") == 0);
    assert(range->type == BIGIP_RANGE_WORDS && range->word_count == 2);
    assert(strcmp(range->words[0], "blue") == 0 && strcmp(range->text, "one of blue, green") == 0);
    bigip_variable_free(found);

    // The device has a value that its range does not permit. Its default is a number.
    found = variable_of(device, view, "lab.count", false);
    value = bigip_variable_get(found);
    assert(value->type == BIGIP_VARIABLE_OUTSIDE && strcmp(value->text, "17") == 0);
    bigip_variable_free(found);
    found = variable_of(device, view, "lab.count", true);
    value = bigip_variable_get(found);
    range = bigip_variable_permits(found);
    assert(value->type == BIGIP_VARIABLE_NUMBER && value->number == -1);
    assert(range->type == BIGIP_RANGE_INTEGER && range->max.type == BIGIP_VARIABLE_NUMBER);
    assert(range->min.number == -1 && range->max.number == 16);
    bigip_variable_free(found);

    found = variable_of(device, view, "lab.large", true);
    value = bigip_variable_get(found);
    assert(value->type == BIGIP_VARIABLE_LARGE_NUMBER && value->large_number == UINT64_MAX);
    assert(bigip_variable_permits(found)->min.type == BIGIP_VARIABLE_UNSET);
    bigip_variable_free(found);

    found = variable_of(device, view, "lab.address", false);
    value = bigip_variable_get(found);
    assert(value->type == BIGIP_VARIABLE_ADDRESS && strcmp(value->text, "192.0.2.1%2") == 0);
    bigip_variable_free(found);
    found = variable_of(device, view, "lab.address", true);
    value = bigip_variable_get(found);
    assert(value->type == BIGIP_VARIABLE_UNSET && value->text == NULL);
    bigip_variable_free(found);

    // No call gives the value of a secret, and the error does not have it.
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    found = NULL;
    assert(bigip_device_key(device, "sys/db", "lab.password", &key, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_view_variable(view, key, &found, &error) == BIGIP_FAILED && found == NULL);
    assert(strstr(bigip_error_message(error), "hunter2") == NULL);
    expect_code(error, "bigip.view.not-loaded");
    assert(bigip_view_variable_range(view, key, &found, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_variable_get(found)->type == BIGIP_VARIABLE_UNSET);
    assert(bigip_variable_permits(found)->type == BIGIP_RANGE_TEXT);
    bigip_variable_free(found);

    bigip_key_free(key);
    bigip_view_free(view);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_drivers_free(drivers);
    bigip_driver_free(driver);
    bigip_connection_free(file);
}

typedef struct {
    unsigned reads;
    unsigned status;
    const char *body;
} certificate_reply;

static bool read_certificates(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    certificate_reply *reply = context;
    const char path[] = "/mgmt/tm/sys/file/ssl-cert";
    assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
    assert(strncmp(request->target, path, sizeof path - 1) == 0);
    assert(request->target[sizeof path - 1] == '\0' || request->target[sizeof path - 1] == '?');
    ++reply->reads;
    return bigip_rest_answer_set_status(answer, reply->status) &&
        bigip_rest_answer_add_body(answer, reply->body, strlen(reply->body));
}

static bigip_certificate_expiry *load_certificate_expiry(certificate_reply *reply) {
    const bigip_exchange *exchange = bigip_exchange_new(read_certificates, reply, NULL, NULL);
    bigip_adaptor *adaptor = open_driver(exchange, NULL);
    bigip_exchange_free(exchange);
    bigip_device *device = device_of(adaptor);
    const char *const kinds[] = {"sys/file/ssl-cert"};
    bigip_load_options options = {.kinds = kinds, .kind_count = 1, .whole = true, .partial = true};
    bigip_view *view = NULL;
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);
    const unsigned reads = reply->reads;
    bigip_certificate_expiry *inventory = NULL;
    assert(bigip_view_certificate_expiry(view, &inventory, NULL) == BIGIP_SUCCEEDED);
    assert(reply->reads == reads && reads != 0);
    bigip_view_free(view);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    return inventory;
}

static bool read_log_profiles(void *context, const bigip_rest_message *request,
                              bigip_rest_answer *answer) {
    (void)context;
    const char path[] = "/mgmt/tm/security/log/profile";
    assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
    assert(strncmp(request->target, path, sizeof path - 1) == 0);
    assert(request->target[sizeof path - 1] == '\0' || request->target[sizeof path - 1] == '?');
    const char body[] = "{\"items\":["
        "{\"name\":\"system\",\"partition\":\"Common\",\"fullPath\":\"/Common/system\",\"builtIn\":\"enabled\",\"generation\":12},"
        "{\"name\":\"user\",\"partition\":\"Common\",\"fullPath\":\"/Common/user\",\"builtIn\":\"disabled\",\"generation\":14},"
        "{\"name\":\"unread\",\"partition\":\"Common\",\"fullPath\":\"/Common/unread\"}]}";
    return bigip_rest_answer_set_status(answer, 200) &&
        bigip_rest_answer_add_body(answer, body, sizeof body - 1);
}

static void log_profiles_classify_observed_markers(void) {
    const bigip_exchange *exchange = bigip_exchange_new(read_log_profiles, NULL, NULL, NULL);
    bigip_adaptor *adaptor = open_driver(exchange, NULL);
    bigip_exchange_free(exchange);
    bigip_device *device = device_of(adaptor);
    const char *const kinds[] = {"security/log/profile"};
    bigip_load_options options = {.kinds = kinds, .kind_count = 1, .whole = true};
    bigip_view *view = NULL;
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);
    const char *const names[] = {"/Common/system", "/Common/user", "/Common/unread"};
    const bigip_classification_kind expected[] = {
        BIGIP_CLASSIFICATION_SYSTEM, BIGIP_CLASSIFICATION_USER, BIGIP_CLASSIFICATION_UNKNOWN,
    };
    for (size_t i = 0; i < 3; ++i) {
        bigip_key *key = NULL;
        assert(bigip_device_key(device, kinds[0], names[i], &key, NULL) == BIGIP_SUCCEEDED);
        const bigip_observation *observation = bigip_view_get(view, key);
        assert(observation != NULL);
        const bigip_classification actual = bigip_observation_classification(observation);
        assert(actual.kind == expected[i]);
        if (actual.kind == BIGIP_CLASSIFICATION_UNKNOWN) {
            assert(actual.field == NULL && actual.source == NULL && !actual.has_revision);
        } else {
            assert(strcmp(actual.field, "built-in") == 0 && strcmp(actual.source, "rest") == 0);
            assert(actual.has_revision && actual.revision == (i == 0 ? 12 : 14));
        }
        bigip_key_free(key);
    }
    assert(bigip_observation_classification(NULL).kind == BIGIP_CLASSIFICATION_UNKNOWN);
    bigip_view_free(view);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
}

static void certificate_expiry_preserves_file_state_and_inventory_coverage(void) {
    certificate_reply reply = {0, 200,
        "{\"items\":[{\"name\":\"valid.crt\",\"partition\":\"Common\",\"fullPath\":\"/Common/valid.crt\","
        "\"expirationDate\":-1},{\"name\":\"invalid.crt\",\"partition\":\"Common\","
        "\"fullPath\":\"/Common/invalid.crt\",\"expirationDate\":\"soon\"}]}"};
    bigip_certificate_expiry *inventory = load_certificate_expiry(&reply);
    assert(strcmp(bigip_certificate_expiry_authority(inventory), "east-a") == 0);
    assert(bigip_certificate_expiry_complete(inventory));
    assert(bigip_certificate_expiry_count(inventory) == 2);
    bigip_certificate_timestamp read_at;
    assert(bigip_certificate_expiry_read_at(inventory, &read_at));
    assert(read_at.seconds > 0 && read_at.nanoseconds < 1000000000);
    bigip_certificate_expiry_refusal_record refusal;
    assert(!bigip_certificate_expiry_refusal(inventory, &refusal));
    bigip_certificate_expiry_row row;
    assert(bigip_certificate_expiry_at(inventory, 0, &row));
    assert(strcmp(bigip_key_name(row.key), "/Common/invalid.crt") == 0);
    assert(row.state == BIGIP_CERTIFICATE_EXPIRY_INVALID);
    assert(bigip_certificate_expiry_at(inventory, 1, &row));
    assert(strcmp(bigip_key_name(row.key), "/Common/valid.crt") == 0);
    assert(row.state == BIGIP_CERTIFICATE_EXPIRES && row.expires.seconds == -1 && row.expires.nanoseconds == 0);
    assert(!bigip_certificate_expiry_at(inventory, 2, &row));
    assert(!bigip_certificate_expiry_at(inventory, 0, NULL));
    bigip_certificate_expiry_free(inventory);

    reply = (certificate_reply){0, 200, "{\"items\":[]}"};
    inventory = load_certificate_expiry(&reply);
    assert(bigip_certificate_expiry_complete(inventory) && bigip_certificate_expiry_count(inventory) == 0);
    bigip_certificate_expiry_free(inventory);

    reply = (certificate_reply){0, 403, "{\"code\":403,\"message\":\"Certificate list refused\"}"};
    inventory = load_certificate_expiry(&reply);
    assert(!bigip_certificate_expiry_complete(inventory) && bigip_certificate_expiry_count(inventory) == 0);
    assert(bigip_certificate_expiry_refusal(inventory, &refusal));
    assert(strcmp(refusal.class_name, "denied") == 0 && refusal.code[0] != '\0');
    bigip_certificate_expiry_free(inventory);

    inventory = NULL;
    bigip_error *error = NULL;
    assert(bigip_view_certificate_expiry(NULL, &inventory, &error) == BIGIP_FAILED);
    assert(inventory == NULL);
    expect_code(error, "bigip.c.argument");
}

static bool ucs_stream_reply(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    assert(strcmp(request->method, "GET") == 0);
    const char *range = NULL;
    char range_text[64];
    for (size_t index = 0; index < request->header_count; index++) {
        const bigip_rest_header header = request->headers[index];
        const char *key = "content-range";
        if (header.name.length == strlen(key) && memcmp(header.name.data, key, header.name.length) == 0) {
            assert(range == NULL && header.value.length < sizeof range_text);
            memcpy(range_text, header.value.data, header.value.length);
            range_text[header.value.length] = '\0';
            range = range_text;
        }
    }
    UcsStreamReply reply;
    ucs_fixture_read(context, request->target, range, &reply);
    return bigip_rest_answer_set_status(answer, 200) &&
           (!reply.range || bigip_rest_answer_add_header(answer, "Content-Range", reply.range)) &&
           bigip_rest_answer_add_body(answer, reply.body, reply.size);
}

typedef struct {
    pthread_t caller;
    unsigned writes;
    unsigned flushes;
    bool refuse;
} UcsStage;

static bool ucs_stage_write(void *context, bigip_bytes part) {
    UcsStage *stage = context;
    assert(pthread_equal(stage->caller, pthread_self()));
    if (stage->writes++ == 0) {
        assert(part.length == UCS_TEST_FIRST && memcmp(part.data, UCS_TEST_BODY, part.length) == 0);
    } else {
        assert(stage->writes == 2 && part.length == 5);
    }
    return !stage->refuse;
}

static bool ucs_stage_flush(void *context) {
    UcsStage *stage = context;
    assert(pthread_equal(stage->caller, pthread_self()));
    assert(stage->writes == 2);
    ++stage->flushes;
    return true;
}

static bigip_bytes ucs_text(const char *text) {
    return (bigip_bytes){(const uint8_t *)text, strlen(text)};
}

static void streamed_encrypted_ucs_checks_c_staging_and_receipt(void) {
    UcsStreamFixture fixture = {0};
    const bigip_exchange *exchange = bigip_exchange_new(ucs_stream_reply, &fixture, NULL, NULL);
    assert(exchange);
    bigip_exchange_set_verifies_tls(exchange, true);
    bigip_connection *base = driver_connection(exchange);
    bigip_connection *login = NULL;
    assert(bigip_connection_with_account(base, "ucs-reader", &login, NULL) == BIGIP_SUCCEEDED);
    bigip_exchange_free(exchange);
    bigip_connection_free(base);
    bigip_drivers *drivers = bigip_drivers_new();
    add_driver(drivers, "east-a", login, bigip_driver_rest);
    bigip_adaptor *adaptor = open_drivers(drivers, NULL);
    bigip_device *device = device_of(adaptor);
    const bigip_encrypted_ucs_request request = {
        {ucs_text(UCS_TEST_MEMBER), ucs_text(UCS_TEST_VERSION), ucs_text(UCS_TEST_BUILD)},
        "reviewed.ucs", UCS_TEST_SHA256, UCS_TEST_SIZE,
    };
    UcsStage stage = {.caller = pthread_self()};
    const bigip_ucs_writer writer = {&stage, ucs_stage_write, ucs_stage_flush};
    bigip_ucs_receipt *receipt = NULL;
    bigip_error *error = NULL;

    assert(bigip_device_download_encrypted_ucs(device, &request, UCS_TEST_SIZE, &writer, NULL,
                                                NULL, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.c.argument");
    bigip_ucs_writer incomplete = writer;
    incomplete.flush = NULL;
    assert(bigip_device_download_encrypted_ucs(device, &request, UCS_TEST_SIZE, &incomplete, NULL,
                                                &receipt, &error) == BIGIP_FAILED);
    assert(receipt == NULL && fixture.downloads == 0);
    expect_code(error, "bigip.c.argument");

    bigip_call *call = bigip_call_new(5000);
    assert(bigip_device_download_encrypted_ucs(device, &request, UCS_TEST_SIZE, &writer, call,
                                                &receipt, NULL) == BIGIP_SUCCEEDED);
    bigip_call_free(call);
    bigip_ucs_receipt_info info;
    assert(bigip_ucs_receipt_get_info(receipt, &info));
    assert(info.size == UCS_TEST_SIZE && info.sha256.length == 64);
    assert(memcmp(info.sha256.data, UCS_TEST_SHA256, 64) == 0);
    assert(info.device.member.length == strlen(UCS_TEST_MEMBER));
    assert(memcmp(info.device.member.data, UCS_TEST_MEMBER, info.device.member.length) == 0);
    assert(fixture.downloads == 2 && stage.writes == 2 && stage.flushes == 1);

    fixture.downloads = stage.writes = stage.flushes = 0;
    stage.refuse = true;
    bigip_ucs_receipt *failed = receipt;
    assert(bigip_device_download_encrypted_ucs(device, &request, UCS_TEST_SIZE, &writer, NULL,
                                                &failed, &error) == BIGIP_FAILED);
    assert(failed == NULL && fixture.downloads == 1 && stage.writes == 1 && stage.flushes == 0);
    expect_code(error, "bigip.file.sink");

    fixture.downloads = stage.writes = 0;
    stage.refuse = false;
    fixture.changed = true;
    assert(bigip_device_download_encrypted_ucs(device, &request, UCS_TEST_SIZE, &writer, NULL,
                                                &failed, &error) == BIGIP_FAILED);
    assert(failed == NULL && fixture.downloads == 2 && stage.writes == 2 && stage.flushes == 0);
    expect_code(error, "bigip.file.digest");

    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    assert(bigip_ucs_receipt_get_info(receipt, &info) && info.size == UCS_TEST_SIZE);
    bigip_ucs_receipt_free(receipt);
}

int main(void) {
    streamed_encrypted_ucs_checks_c_staging_and_receipt();
    the_library_refuses_headers_of_another_version();
    private_authorities_need_a_certificate_and_verification();
    a_load_gives_a_typed_view();
    an_estate_load_has_a_result_for_each_device();
    links_go_from_a_virtual_server_to_a_certificate_and_back();
    a_database_variable_has_its_own_type();
    the_state_of_a_device_is_a_struct();
    network_lists_go_to_json_and_come_back();
    a_push_goes_to_json_and_comes_back();
    a_workload_status_names_the_unknown_and_the_absent();
    an_onboarding_error_gives_no_report_and_shows_no_document();
    onboarding_results_lend_fields_and_keep_json_available();
    certificate_expiry_preserves_file_state_and_inventory_coverage();
    log_profiles_classify_observed_markers();
    a_transaction_commits_and_reverts();
    a_named_entry_is_added_or_deleted();
    edits_converge_pending_and_a_stored_preview();
    refused_credentials_stay_with_the_caller();
    a_driver_of_the_program_carries_a_secret();
    the_inputs_of_an_iapp_give_a_warning();
    a_limit_ends_the_wait_and_not_the_run();
    a_callback_finds_the_call_that_it_serves();
    a_cancel_from_another_thread_ends_the_wait_and_not_the_run();
    a_prepared_transaction_switches_on_commit_or_stops();
    an_owner_that_traffic_uses_changes_by_copy_or_in_place();
    an_ordered_list_reads_and_writes_through_its_first_driver(false);
    an_ordered_list_reads_and_writes_through_its_first_driver(true);
    an_adoption_is_a_claim_that_blocks_another_owner();
    native_workload_roles_place_estate_participants();
    an_estate_stage_prepares_and_recovers_a_lost_switch();
    a_person_ends_a_stage_that_stays_decided();
    estate_rules_run_before_any_prepare_write();
    the_statistics_facet_preserves_counts_and_diagnostics();
    a_persistence_count_is_scoped_to_the_verified_device();
    a_driver_runs_raw_operations_without_an_adaptor();
    an_exchange_can_load_from_the_device_that_calls_it();
    puts("adaptor: ok");
    return 0;
}
