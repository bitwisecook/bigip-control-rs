// SPDX-License-Identifier: MIT

#include "c/bigip.h"
#include "../../../tests/connection_lookup_fixture.h"

#undef NDEBUG
#include <assert.h>
#include <string.h>

static const char SECRET[] = "sentinel-hunter2";
static const char VERSION[] =
    "{\"entries\":{\"version\":{\"nestedStats\":{\"entries\":{"
    "\"Version\":{\"description\":\"21.1.0.1\"},\"Build\":{\"description\":\"0.0.26\"}}}}}}";
static const char MACHINE[] = "{\"items\":[{\"selfDevice\":true,\"machineId\":\"lab\"}]}";
static const char MONITOR[] =
    "{\"kind\":\"tm:ltm:monitor:http:httpstate\",\"name\":\"probe\",\"fullPath\":\"/Common/probe\"";
static const char INVENTORY[] = "/mgmt/tm/ltm/monitor/http?"
    "%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition"
    "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0";

static const char POOLS[] = "/mgmt/tm/ltm/pool?"
    "%24select=description%2CfullPath%2Cgeneration%2Cname%2Cpartition"
    "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0";
static const char LISTENERS[] = "/mgmt/tm/ltm/virtual?"
    "%24select=fullPath%2Cgeneration%2Cname%2Cpartition%2Cpool"
    "&%24filter=partition%20eq%20Common&%24top=3&%24skip=0";
static const char LISTENER_SEARCH[] = "/mgmt/tm/ltm/virtual?"
    "%24select=destination%2CfullPath%2Cgeneration%2Cname%2Cpartition%2Cpool"
    "&%24filter=partition%20eq%20Common&%24top=3&%24skip=0";

typedef enum { ANSWERS, GIVES_NO_STATUS, IS_OFFLINE } behaviour;

// A device in memory that has one monitor.
typedef struct {
    behaviour behaviour;
    int calls;
    int releases;
    int lookups;
    bool wrong_origin;
    int rrd_reads;
    bool change_after_rrd;
    int pool_reads;
    int listener_reads;
    bool changed_pool;
    bool refuse_listener;
} device;

static void release_device(void *context) {
    ++((device *)context)->releases;
}

static bool add_text(bigip_rest_answer *answer, const char *text) {
    return bigip_rest_answer_add_body(answer, text, strlen(text));
}

static bool send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    device *lab = context;
    ++lab->calls;
    for (size_t i = 0; i < request->header_count; ++i) {
        assert(request->headers[i].name.length != strlen("authorization") ||
               memcmp(request->headers[i].name.data, "authorization", request->headers[i].name.length) != 0);
    }
    if (lab->behaviour == IS_OFFLINE) return false;
    assert(!bigip_rest_answer_set_status(answer, 0) && !bigip_rest_answer_set_status(answer, 1000));
    assert(!bigip_rest_answer_add_header(answer, "not a name", "text"));
    assert(!bigip_rest_answer_add_header(answer, "X-Text", "two\nlines"));
    assert(!bigip_rest_answer_add_header(answer, NULL, "text") && !bigip_rest_answer_add_header(answer, "X-Text", NULL));
    assert(!bigip_rest_answer_add_body(answer, NULL, 1) && bigip_rest_answer_add_body(answer, NULL, 0));
    assert(bigip_rest_answer_add_header(answer, "Content-Type", "application/json"));
    assert(bigip_rest_answer_add_header(answer, "Set-Cookie", "a=1"));
    assert(bigip_rest_answer_add_header(answer, "Set-Cookie", "b=\xe9"));
    if (lab->behaviour == GIVES_NO_STATUS) return true;
    assert(bigip_rest_answer_set_status(answer, 200));
    if (strcmp(request->target, "/mgmt/tm/sys/version") == 0) return add_text(answer, VERSION);
    if (strcmp(request->target, "/mgmt/tm/cm/device") == 0) {
        if (lab->change_after_rrd && lab->rrd_reads != 0) {
            return add_text(answer, "{\"items\":[{\"selfDevice\":true,\"machineId\":\"other\"}]}");
        }
        return add_text(answer, MACHINE);
    }
    if (strcmp(request->target, "/mgmt/tm/util/bash") == 0) {
        static const char command[] = "rrdtool fetch /var/rrd/memory AVERAGE --resolution 30 --start 1700000000 --end 1700000110";
        char body[1024];
        assert(strcmp(request->method, "POST") == 0 && request->body.length < sizeof(body));
        memcpy(body, request->body.data, request->body.length);
        body[request->body.length] = '\0';
        assert(strstr(body, command) && strstr(body, "unset RRDCACHED_ADDRESS"));
        ++lab->rrd_reads;
        return add_text(answer, "{\"kind\":\"tm:util:bash:runstate\",\"commandResult\":"
            "\"Rtmmused Rtmmmemory\\n1700000040: NaN 0\\n1700000100: 25.25 90\\n"
            "\\n__bigip_shell_status=0\\n\"}");
    }
    if (strcmp(request->target, CONNECTION_LOOKUP_TARGET) == 0) {
        ++lab->lookups;
        assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
        return add_text(answer, lab->wrong_origin ? CONNECTION_LOOKUP_REPLY("8444") : CONNECTION_LOOKUP_REPLY("8443"));
    }
    if (strcmp(request->target, INVENTORY) == 0) {
        assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
        return add_text(answer, "{\"kind\":\"tm:ltm:monitor:http:httpcollectionstate\","
                        "\"totalItems\":1,\"items\":[{\"name\":\"probe\",\"partition\":\"Common\","
                        "\"fullPath\":\"/Common/probe\",\"generation\":12,\"interval\":5}]}");
    }
    if (strcmp(request->target, POOLS) == 0) {
        ++lab->pool_reads;
        if (lab->changed_pool) {
            return add_text(answer, "{\"kind\":\"tm:ltm:pool:poolcollectionstate\","
                            "\"totalItems\":1,\"items\":[{\"name\":\"back\",\"partition\":\"Common\","
                            "\"fullPath\":\"/Common/back\",\"generation\":43,\"description\":\"updated\"}]}");
        }
        assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
        return add_text(answer, "{\"kind\":\"tm:ltm:pool:poolcollectionstate\","
                        "\"totalItems\":1,\"items\":[{\"name\":\"back\",\"partition\":\"Common\","
                        "\"fullPath\":\"/Common/back\",\"generation\":42,\"description\":\"backend\"}]}");
    }
    if (strcmp(request->target, LISTENERS) == 0 || strcmp(request->target, LISTENER_SEARCH) == 0) {
        ++lab->listener_reads;
        if (lab->refuse_listener) return false;
        assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
        return add_text(answer, "{\"kind\":\"tm:ltm:virtual:virtualcollectionstate\","
                        "\"totalItems\":2,\"items\":["
                        "{\"name\":\"front\",\"partition\":\"Common\",\"fullPath\":\"/Common/front\","
                        "\"generation\":7,\"pool\":\"/Common/back\",\"destination\":\"/Common/192.0.2.1%42:443\"},"
                        "{\"name\":\"pending\",\"partition\":\"Common\",\"fullPath\":\"/Common/pending\","
                        "\"generation\":9,\"pool\":\"/Common/missing\",\"destination\":\"/Common/192.0.2.1:443\"}]}");
    }
    assert(strcmp(request->target, "/mgmt/tm/ltm/monitor/http/~Common~probe") == 0);
    assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
    return add_text(answer, MONITOR) && add_text(answer, "}");
}

static void check_message(bigip_error **error, const char *expected) {
    assert(*error && strstr(bigip_error_record(*error), expected) && !strstr(bigip_error_record(*error), SECRET));
    bigip_error_free(*error);
    *error = NULL;
}

static bigip_driver *rest_driver(const bigip_exchange *exchange) {
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    assert(bigip_connection_exchange(exchange, &connection, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_rest(connection, &driver, NULL) == BIGIP_SUCCEEDED);
    bigip_connection_free(connection);
    return driver;
}

static void check_snapshot_paging(bigip_inventory_snapshot *snapshot) {
    bigip_error *error = NULL;
    bigip_inventory_scan *scan = NULL;
    bigip_inventory_scan *other = NULL;
    const char *fields[] = {"default-pool"};
    const bigip_inventory_query selected = {"ltm/virtual", "Common", fields, 1, true};
    const bigip_inventory_query identities = {"ltm/virtual", "Common", NULL, 0, true};
    assert(bigip_inventory_snapshot_scan(snapshot, &selected, NULL, &scan, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_snapshot_scan(snapshot, &identities, NULL, &other, &error) == BIGIP_SUCCEEDED);
    assert(scan && other && !error && !bigip_inventory_scan_has_coverage(scan));
    assert(bigip_inventory_scans_share_revision(scan, other));
    bigip_inventory_snapshot_free(snapshot);

    bigip_inventory_page *page = NULL;
    assert(bigip_inventory_scan_page(scan, 1, NULL, NULL, &page, &error) == BIGIP_SUCCEEDED);
    assert(page && !error && bigip_inventory_page_count(page) == 1);
    const bigip_observation *row = bigip_inventory_page_at(page, 0);
    assert(row && bigip_inventory_page_at(page, 1) == NULL);
    assert(strcmp(bigip_key_name(bigip_observation_key(row)), "/Common/front") == 0);
    assert(bigip_observation_field_count(row) == 1 && bigip_observation_field(row, "default-pool"));
    bigip_inventory_cursor *cursor = bigip_inventory_cursor_copy(bigip_inventory_page_next(page));
    assert(cursor);
    bigip_inventory_page_free(page);

    assert(bigip_inventory_scan_page(other, 1, cursor, NULL, &page, &error) == BIGIP_FAILED);
    assert(!page && error && strcmp(bigip_error_code(error), "bigip.inventory.continuation") == 0);
    bigip_error_free(error);
    error = NULL;

    bigip_call *call = bigip_call_new(0);
    bigip_call_cancel(call);
    assert(bigip_inventory_scan_page(scan, 1, cursor, call, &page, &error) == BIGIP_FAILED);
    assert(!page && error && strcmp(bigip_error_code(error), "bigip.wait.cancelled") == 0);
    bigip_error_free(error);
    error = NULL;
    bigip_call_free(call);

    assert(bigip_inventory_scan_page(scan, 1, cursor, NULL, &page, &error) == BIGIP_SUCCEEDED);
    assert(page && !error && bigip_inventory_page_count(page) == 1 && !bigip_inventory_page_next(page));
    bigip_inventory_cursor_free(cursor);
    bigip_inventory_scan_free(scan);
    row = bigip_inventory_page_at(page, 0);
    assert(row && strcmp(bigip_key_name(bigip_observation_key(row)), "/Common/pending") == 0);
    bigip_inventory_page_free(page);

    assert(bigip_inventory_scan_page(other, 2, NULL, NULL, &page, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_page_count(page) == 2 && !bigip_inventory_page_next(page));
    row = bigip_inventory_page_at(page, 0);
    assert(row && bigip_observation_field_count(row) == 0);
    bigip_inventory_page_free(page);
    bigip_inventory_scan_free(other);
}

static void check_snapshot(const bigip_driver *driver, device *lab) {
    const char *description[] = {"description"};
    const char *default_pool[] = {"default-pool", "destination"};
    const bigip_rest_inventory_request pool_request = {"site", "ltm/pool", "Common", description, 1, 2, 2};
    const bigip_rest_inventory_request listener_request = {"site", "ltm/virtual", "Common", default_pool, 2, 3, 3};
    bigip_error *error = NULL;
    bigip_rest_inventory *pools = NULL;
    bigip_rest_inventory *listeners = NULL;
    assert(bigip_driver_inventory_rest(driver, NULL, &pool_request, NULL, &pools, &error) == BIGIP_SUCCEEDED);
    assert(bigip_driver_inventory_rest(driver, NULL, &listener_request, NULL, &listeners, &error) == BIGIP_SUCCEEDED);

    const int calls = lab->calls;
    const bigip_rest_inventory *captures[] = {pools, listeners};
    const bigip_rest_inventory *duplicates[] = {pools, pools};
    bigip_inventory_snapshot *snapshot = NULL;
    assert(bigip_inventory_snapshot_new(duplicates, 2, NULL, &snapshot, &error) == BIGIP_FAILED);
    assert(!snapshot && error && strcmp(bigip_error_code(error), "bigip.inventory.duplicate") == 0);
    bigip_error_free(error);
    error = NULL;

    bigip_call *call = bigip_call_new(0);
    bigip_call_cancel(call);
    assert(bigip_inventory_snapshot_new(captures, 2, call, &snapshot, &error) == BIGIP_FAILED);
    assert(!snapshot && error && strcmp(bigip_error_code(error), "bigip.wait.cancelled") == 0);
    bigip_call_free(call);
    bigip_error_free(error);
    error = NULL;

    assert(bigip_inventory_snapshot_new(captures, 2, NULL, &snapshot, &error) == BIGIP_SUCCEEDED);
    assert(snapshot && !error);
    bigip_rest_inventory_free(pools);
    bigip_rest_inventory_free(listeners);
    const bigip_view *view = bigip_inventory_snapshot_view(snapshot);
    assert(view && bigip_view_count(view) == 3 && strcmp(bigip_view_authority(view), "site") == 0);
    bigip_key *front = NULL;
    bigip_key *pending = NULL;
    bigip_key *back = NULL;
    assert(bigip_key_new("ltm/virtual", "/Common/front", &front, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_key_new("ltm/virtual", "/Common/pending", &pending, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_key_new("ltm/pool", "/Common/back", &back, NULL) == BIGIP_SUCCEEDED);
    const bigip_observation *target = NULL;
    bigip_inventory_link link;
    assert(bigip_inventory_snapshot_link(snapshot, front, "default-pool", &target, &link, &error) == BIGIP_SUCCEEDED);
    assert(target && target == bigip_view_get(view, back) && link == BIGIP_INVENTORY_LINK_RESOLVED && !error);
    uint64_t generation = 0;
    assert(bigip_observation_revision(target, &generation) && generation == 42);
    assert(bigip_inventory_snapshot_link(snapshot, pending, "default-pool", &target, &link, &error) == BIGIP_SUCCEEDED);
    assert(!target && link == BIGIP_INVENTORY_LINK_NOT_LOADED && !error);
    assert(bigip_inventory_snapshot_link(snapshot, front, "rules", &target, &link, &error) == BIGIP_SUCCEEDED);
    assert(!target && link == BIGIP_INVENTORY_LINK_NOT_LOADED && !error);
    bigip_key_free(front);
    bigip_key_free(pending);
    bigip_key_free(back);
    const char *search_query =
        "{\"criteria\":[{\"type\":\"name\",\"text\":\"frnt\",\"max_edits\":1},"
        "{\"type\":\"field\",\"field\":\"default-pool\",\"test\":{\"match\":\"equals\","
        "\"value\":{\"type\":\"text\",\"value\":\"/Common/back\"}}}],\"fields\":[]}";
    bigip_inventory_scan *search = NULL;
    assert(bigip_inventory_snapshot_search_json(snapshot, search_query, NULL, &search, &error) == BIGIP_SUCCEEDED);
    assert(search && !error && !bigip_inventory_scan_has_coverage(search));
    bigip_inventory_page *page = NULL;
    assert(bigip_inventory_scan_page(search, 2, NULL, NULL, &page, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_page_count(page) == 1 && !bigip_inventory_page_next(page));
    const bigip_observation *match = bigip_inventory_page_at(page, 0);
    assert(match && strcmp(bigip_key_name(bigip_observation_key(match)), "/Common/front") == 0);
    assert(bigip_observation_field_count(match) == 0);
    bigip_inventory_page_free(page);
    bigip_inventory_scan_free(search);
    search = NULL;
    assert(bigip_inventory_snapshot_search_json(snapshot, "{\"criteria\":[]}", NULL, &search, &error) == BIGIP_FAILED);
    assert(!search && error && strcmp(bigip_error_code(error), "bigip.inventory.search") == 0);
    bigip_error_free(error);
    error = NULL;
    const bigip_data endpoint = {.type = BIGIP_DATA_ENDPOINT, .text = "192.0.2.1%42:443"};
    bigip_inventory_criterion criteria[] = {
        {.type = BIGIP_INVENTORY_ADDRESS, .field = "destination", .text = "192.0.2.1",
         .domain = BIGIP_INVENTORY_EXACT_DOMAIN, .route_domain = 42},
        {.type = BIGIP_INVENTORY_FIELD_EQUALS, .field = "destination", .value = &endpoint},
    };
    bigip_inventory_search_query typed = {
        .kind = "ltm/virtual", .partition = "Common", .criteria = criteria, .criterion_count = 2,
    };
    assert(bigip_inventory_snapshot_search(snapshot, &typed, NULL, &search, &error) == BIGIP_SUCCEEDED);
    assert(search && !error && !bigip_inventory_scan_has_coverage(search));
    page = NULL;
    assert(bigip_inventory_scan_page(search, 2, NULL, NULL, &page, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_page_count(page) == 1);
    match = bigip_inventory_page_at(page, 0);
    assert(strcmp(bigip_key_name(bigip_observation_key(match)), "/Common/front") == 0);
    bigip_inventory_page_free(page);
    bigip_inventory_scan_free(search);

    typed.criterion_count = 1;
    criteria[0].domain = BIGIP_INVENTORY_UNQUALIFIED_DOMAIN;
    search = NULL;
    assert(bigip_inventory_snapshot_search(snapshot, &typed, NULL, &search, &error) == BIGIP_SUCCEEDED);
    page = NULL;
    assert(bigip_inventory_scan_page(search, 2, NULL, NULL, &page, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_page_count(page) == 1);
    match = bigip_inventory_page_at(page, 0);
    assert(strcmp(bigip_key_name(bigip_observation_key(match)), "/Common/pending") == 0);
    bigip_inventory_page_free(page);
    bigip_inventory_scan_free(search);
    check_snapshot_paging(snapshot);
    assert(lab->calls == calls);
}

static void check_inventory_refresh(const bigip_driver *driver, device *lab) {
    const char *description[] = {"description"};
    const char *default_pool[] = {"default-pool"};
    const bigip_rest_inventory_request requests[] = {
        {"site", "ltm/pool", "Common", description, 1, 2, 2},
        {"site", "ltm/virtual", "Common", default_pool, 1, 3, 3},
    };
    const bigip_inventory_scope scopes[] = {{"ltm/pool", "Common"}, {"ltm/virtual", "Common"}};
    const bigip_inventory_scope invalid_scope[] = {{"ltm/pool", "Common"}, {"ltm/pool", "Other"}};
    const bigip_inventory_scope repeated[] = {scopes[0], scopes[0]};
    const bigip_inventory_query pool_query = {"ltm/pool", "Common", NULL, 0, false};
    bigip_inventory_set *set = NULL;
    bigip_inventory_snapshot *before = NULL, *failed = NULL, *after = NULL;
    bigip_inventory_scan *original_scan = NULL, *failed_scan = NULL, *updated_scan = NULL;
    bigip_rest_inventory *original_listeners = NULL, *retained_listeners = NULL;
    bigip_error *error = NULL;

    assert(bigip_driver_inventory_set(driver, NULL, requests, 2, NULL, &set, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_set_snapshot(set, NULL, &before, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_snapshot_scan(before, &pool_query, NULL, &original_scan, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_set_projection(set, &scopes[1], &original_listeners, &error) == BIGIP_SUCCEEDED);

    const int initial_calls = lab->calls;
    assert(bigip_inventory_set_refresh(set, NULL, 0, NULL, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_set_refresh(set, invalid_scope, 2, NULL, &error) == BIGIP_FAILED);
    assert(error && !strcmp(bigip_error_code(error), "bigip.inventory.scope"));
    bigip_error_free(error);
    error = NULL;
    bigip_call *cancelled = bigip_call_new(0);
    bigip_call_cancel(cancelled);
    assert(bigip_inventory_set_refresh(set, scopes, 2, cancelled, &error) == BIGIP_FAILED);
    assert(error && !strcmp(bigip_error_code(error), "bigip.wait.cancelled"));
    bigip_call_free(cancelled);
    bigip_error_free(error);
    error = NULL;
    assert(lab->calls == initial_calls);

    lab->changed_pool = true;
    lab->refuse_listener = true;
    assert(bigip_inventory_set_refresh(set, scopes, 2, NULL, &error) == BIGIP_FAILED);
    bigip_error_free(error);
    error = NULL;
    assert(bigip_inventory_set_snapshot(set, NULL, &failed, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_snapshot_scan(failed, &pool_query, NULL, &failed_scan, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_scans_share_revision(original_scan, failed_scan));

    const int pool_reads = lab->pool_reads;
    const int listener_reads = lab->listener_reads;
    assert(bigip_inventory_set_refresh(set, repeated, 2, NULL, &error) == BIGIP_SUCCEEDED);
    assert(lab->pool_reads == pool_reads + 1 && lab->listener_reads == listener_reads);
    assert(bigip_inventory_set_snapshot(set, NULL, &after, &error) == BIGIP_SUCCEEDED);
    assert(bigip_inventory_snapshot_scan(after, &pool_query, NULL, &updated_scan, &error) == BIGIP_SUCCEEDED);
    assert(!bigip_inventory_scans_share_revision(original_scan, updated_scan));
    assert(bigip_inventory_set_projection(set, &scopes[1], &retained_listeners, &error) == BIGIP_SUCCEEDED);
    bigip_inventory_set_free(set);

    assert(bigip_rest_inventory_read_at_ms(original_listeners) == bigip_rest_inventory_read_at_ms(retained_listeners));
    bigip_inventory_page *page = NULL;
    assert(bigip_inventory_scan_page(original_scan, 1, NULL, NULL, &page, &error) == BIGIP_SUCCEEDED);
    uint64_t generation = 0;
    assert(bigip_observation_revision(bigip_inventory_page_at(page, 0), &generation) && generation == 42);
    bigip_inventory_page_free(page);
    assert(bigip_inventory_scan_page(updated_scan, 1, NULL, NULL, &page, &error) == BIGIP_SUCCEEDED);
    assert(bigip_observation_revision(bigip_inventory_page_at(page, 0), &generation) && generation == 43);
    bigip_inventory_page_free(page);
    bigip_rest_inventory_free(original_listeners);
    bigip_rest_inventory_free(retained_listeners);
    bigip_inventory_scan_free(original_scan);
    bigip_inventory_scan_free(failed_scan);
    bigip_inventory_scan_free(updated_scan);
    bigip_inventory_snapshot_free(before);
    bigip_inventory_snapshot_free(failed);
    bigip_inventory_snapshot_free(after);
    lab->changed_pool = false;
    lab->refuse_listener = false;
}

static void check_driver(void) {
    device lab = {0};
    char *problem = NULL;
    const bigip_exchange *exchange = bigip_exchange_new(send_request, &lab, release_device, &problem);
    assert(exchange && !problem);
    bigip_driver *driver = rest_driver(exchange);
    bigip_exchange_free(exchange); // the driver shares it
    assert(lab.releases == 0);

    bigip_error *error = NULL;
    const bigip_rest_request request = {"/mgmt/tm/sys/version", NULL, 0, NULL, 0, BIGIP_REST_GET};
    bigip_rest_response *response = NULL;
    assert(bigip_driver_inspect_rest(driver, NULL, &request, NULL, &response, &error) == BIGIP_SUCCEEDED);
    assert(lab.calls > 0 && response && !error && bigip_rest_response_status(response) == 200);
    const bigip_bytes body = bigip_rest_response_body(response);
    assert(body.length == strlen(VERSION) && memcmp(body.data, VERSION, body.length) == 0);
    int cookies = 0;
    for (size_t i = 0; i < bigip_rest_response_header_count(response); ++i) {
        bigip_rest_header header;
        assert(bigip_rest_response_header(response, i, &header));
        if (header.name.length != strlen("set-cookie") || memcmp(header.name.data, "set-cookie", header.name.length) != 0) continue;
        assert(header.value.length == 3 && memcmp(header.value.data, cookies ? "b=\xe9" : "a=1", 3) == 0);
        ++cookies;
    }
    assert(cookies == 2);
    bigip_rest_response_free(response);

    const char *fields[] = {"interval"};
    const bigip_rest_inventory_request scan = {"site", "ltm/monitor/http", "Common", fields, 1, 2, 2};
    bigip_rest_inventory *inventory = NULL;
    assert(bigip_driver_inventory_rest(driver, NULL, &scan, NULL, &inventory, &error) == BIGIP_SUCCEEDED);
    assert(inventory && !error && bigip_rest_inventory_count(inventory) == 1);
    assert(strcmp(bigip_rest_inventory_authority(inventory), "site") == 0);
    assert(strcmp(bigip_rest_inventory_member(inventory), "machineId:lab") == 0);
    assert(strcmp(bigip_rest_inventory_version(inventory), "21.1.0.1") == 0);
    assert(strcmp(bigip_rest_inventory_build(inventory), "0.0.26") == 0);
    assert(bigip_rest_inventory_read_at_ms(inventory) > 0);
    const bigip_observation *row = bigip_rest_inventory_at(inventory, 0);
    assert(row && bigip_rest_inventory_at(inventory, 1) == NULL);
    uint64_t generation = 0;
    assert(bigip_observation_revision(row, &generation) && generation == 12);
    assert(bigip_observation_field_count(row) == 1);
    const bigip_field *interval = bigip_observation_field(row, "interval");
    assert(interval && interval->state == BIGIP_FIELD_KNOWN && interval->value.integer == 5);
    bigip_rest_inventory_free(inventory);
    check_snapshot(driver, &lab);
    check_inventory_refresh(driver, &lab);

    lab.behaviour = IS_OFFLINE;
    assert(bigip_driver_inspect_rest(driver, NULL, &request, NULL, &response, &error) == BIGIP_FAILED);
    check_message(&error, "the function of the driver failed");
    lab.behaviour = GIVES_NO_STATUS;
    assert(bigip_driver_inspect_rest(driver, NULL, &request, NULL, &response, &error) == BIGIP_FAILED);
    check_message(&error, "the function of the driver gave no HTTP status");

    bigip_call *call = bigip_call_new(0);
    bigip_call_cancel(call);
    const int calls = lab.calls;
    assert(bigip_driver_inspect_rest(driver, NULL, &request, call, &response, &error) == BIGIP_FAILED);
    check_message(&error, "bigip.wait.cancelled");
    assert(lab.calls == calls);
    bigip_call_free(call);
    bigip_driver_free(driver);
    assert(lab.releases == 1);
}

static void check_reply(const bigip_driver *driver, const char *request, const char *expected) {
    char *reply = NULL;
    assert(bigip_driver_invoke(driver, NULL, request, NULL, &reply, NULL) == BIGIP_SUCCEEDED);
    assert(reply && strstr(reply, expected) && !strstr(reply, SECRET));
    bigip_text_free(reply);
}

static void check_requests(void) {
    static const char READ[] = "{\"version\":1,\"operation\":\"rest_inspect\",\"input\":"
                               "{\"method\":\"GET\",\"route\":\"/mgmt/tm/sys/version\"}}";
    static const char WRITE[] = "{\"version\":1,\"operation\":\"secret_write\",\"input\":{\"target\":"
        "{\"component\":\"ltm monitor http\",\"object\":\"/Common/probe\",\"field\":\"password\"},"
        "\"token\":{\"secret\":\"checkout-probe\"},\"value\":\"sentinel-hunter2\"}}";
    device lab = {0};
    const bigip_exchange *exchange = bigip_exchange_new(send_request, &lab, release_device, NULL);
    bigip_driver *driver = rest_driver(exchange);
    bigip_exchange_free(exchange);
    check_reply(driver, READ, "\"status\":200");
    const int reads = lab.calls;
    check_reply(driver, WRITE, "bigip.protocol.invalid-request");
    assert(lab.calls == reads);
    check_reply(driver, "sentinel-hunter2", "bigip.protocol.invalid-request");
    lab.behaviour = IS_OFFLINE;
    check_reply(driver, READ, "the function of the driver failed");
    char *reply = NULL;
    assert(bigip_driver_invoke(driver, NULL, NULL, NULL, &reply, NULL) == BIGIP_FAILED && !reply);
    /* Without a driver, only an operation that needs no device succeeds. */
    check_reply(NULL, READ, "bigip.protocol.invalid-request");
    bigip_driver_free(driver);
    assert(lab.releases == 1);
}

static void check_log_evidence(void) {
    static const char monitor[] = "Dec 24 03:55:37 payload-host notice mcpd[20903]: "
        "01070638:5: Pool /Common/backend member 192.0.2.20:443 monitor status down.\n";
    bigip_log_origin origin = {
        BIGIP_LOG_LTM, "site", "machineId:lab", "21.1.0.4", "0.0.3"
    };
    bigip_log_reader *reader = NULL;
    bigip_log_batch *batch = NULL;
    bigip_error *error = NULL;
    bigip_log_origin captured;
    bigip_log_evidence row;

    origin.source = 999;
    assert(bigip_log_reader_new(&origin, &reader, &error) == BIGIP_FAILED && !reader);
    check_message(&error, "bigip.c.argument");
    origin.source = BIGIP_LOG_LTM;
    assert(bigip_log_reader_new(&origin, &reader, &error) == BIGIP_SUCCEEDED && reader && !error);

    const uint8_t *bytes = (const uint8_t *)monitor;
    const size_t split = 39;
    assert(bigip_log_reader_push(reader, bytes, split, 21, &batch, &error) == BIGIP_SUCCEEDED);
    assert(bigip_log_batch_count(batch) == 0 && !bigip_log_batch_at(batch, 0, &row));
    bigip_log_batch_free(batch);
    assert(bigip_log_reader_push(reader, NULL, 1, 21, &batch, &error) == BIGIP_FAILED && !batch);
    check_message(&error, "bigip.c.argument");
    static const uint8_t oversized[16385] = {0};
    assert(bigip_log_reader_push(reader, oversized, sizeof(oversized), 21, &batch, &error)
           == BIGIP_FAILED && !batch);
    check_message(&error, "bigip.c.argument");
    assert(bigip_log_reader_push(reader, bytes + split, sizeof(monitor) - 1 - split, 22,
           &batch, &error) == BIGIP_SUCCEEDED);
    assert(bigip_log_batch_count(batch) == 1 && bigip_log_batch_received_at_ms(batch) == 22);
    assert(bigip_log_batch_at(batch, 0, &row));
    assert(row.kind == BIGIP_LOG_MONITOR_DOWN && strcmp(row.code, "01070638") == 0);
    assert(strcmp(row.pool, "/Common/backend") == 0 && strcmp(row.member, "192.0.2.20:443") == 0);
    bigip_log_batch_free(batch);

    assert(bigip_log_reader_interrupted(reader, 24, &batch, &error) == BIGIP_SUCCEEDED && !error);
    bigip_log_reader_free(reader);
    assert(bigip_log_batch_origin(batch, &captured));
    assert(captured.source == BIGIP_LOG_LTM && strcmp(captured.authority, "site") == 0);
    assert(strcmp(captured.member, "machineId:lab") == 0 && strcmp(captured.build, "0.0.3") == 0);
    assert(bigip_log_batch_count(batch) == 1 && bigip_log_batch_received_at_ms(batch) == 24);
    assert(bigip_log_batch_at(batch, 0, &row) && row.kind == BIGIP_LOG_INTERRUPTED);
    assert(!row.code && !row.pool && !row.member);
    bigip_log_batch_free(batch);
}

static void check_connection_lookup(void) {
    device lab = {0};
    const bigip_exchange *exchange = bigip_exchange_new(send_request, &lab, release_device, NULL);
    bigip_driver *driver = rest_driver(exchange);
    bigip_exchange_free(exchange);

    bigip_connection_filter filters[] = {
        {BIGIP_CONNECTION_CLIENT, {{0x20, 0x01, 0x0d, 0xb8, [15] = 0x80}, 7, 4321, 6, true, true}},
        {BIGIP_CONNECTION_ORIGIN, {.port = 8443, .has_port = true}},
    };
    const bigip_connection_lookup query = {filters, 2, 10};
    bigip_connection_lookup_sample *sample = NULL;
    bigip_error *error = NULL;
    assert(bigip_driver_lookup_connections(driver, NULL, &query, NULL, &sample, &error) == BIGIP_SUCCEEDED);
    assert(sample && !error && lab.lookups == 1);

    bigip_connection_lookup_info info;
    assert(bigip_connection_lookup_sample_info(sample, &info));
    assert(info.count == 1 && info.filter_count == 2 && info.max_rows == 10);
    assert(info.has_read_started_at && info.read_started_nanoseconds < UINT32_C(1000000000));
    assert(info.device.member.length == strlen("machineId:lab") &&
           memcmp(info.device.member.data, "machineId:lab", info.device.member.length) == 0);
    bigip_connection_filter selected;
    assert(bigip_connection_lookup_sample_filter(sample, 0, &selected));
    assert(selected.end == BIGIP_CONNECTION_CLIENT && selected.endpoint.family == 6 &&
           selected.endpoint.has_route_domain && selected.endpoint.route_domain == 7 &&
           memcmp(selected.endpoint.ip_bytes, filters[0].endpoint.ip_bytes, 16) == 0);
    assert(bigip_connection_lookup_sample_filter(sample, 1, &selected));
    assert(selected.end == BIGIP_CONNECTION_ORIGIN && selected.endpoint.family == 0 &&
           selected.endpoint.has_port && selected.endpoint.port == 8443);
    assert(!bigip_connection_lookup_sample_filter(sample, 2, &selected));

    bigip_connection_row row;
    assert(bigip_connection_lookup_sample_row(sample, 0, &row));
    assert(row.client.route_domain == 7 && row.origin.port == 8443);
    assert(row.client_leg.bytes_received.present &&
           row.client_leg.bytes_received.value == UINT64_C(9007199254740993));
    assert(!bigip_connection_lookup_sample_row(sample, 1, &row));
    bigip_connection_lookup_sample_free(sample);
    sample = NULL;

    const int before = lab.calls;
    filters[1].end = BIGIP_CONNECTION_CLIENT;
    assert(bigip_driver_lookup_connections(driver, NULL, &query, NULL, &sample, &error) == BIGIP_FAILED);
    assert(!sample && error && lab.calls == before);
    bigip_error_free(error);
    error = NULL;

    filters[1].end = BIGIP_CONNECTION_ORIGIN;
    lab.wrong_origin = true;
    assert(bigip_driver_lookup_connections(driver, NULL, &query, NULL, &sample, &error) == BIGIP_FAILED);
    assert(!sample && lab.lookups == 2);
    check_message(&error, "bigip.rest.reply");
    bigip_driver_free(driver);
    assert(lab.releases == 1);
}

static void check_rrd_history(void) {
    device lab = {0};
    const bigip_exchange *exchange = bigip_exchange_new(send_request, &lab, release_device, NULL);
    assert(exchange);
    bigip_driver *driver = rest_driver(exchange);
    bigip_exchange_free(exchange);

    const bigip_rrd_query query = {BIGIP_RRD_MEMORY, 1700000000, 1700000110, 30};
    bigip_rrd_query invalid = query;
    invalid.dataset = 99;
    bigip_rrd_sample *sample = NULL;
    bigip_error *error = NULL;
    assert(bigip_driver_rrd_history(driver, NULL, &invalid, NULL, &sample, &error) == BIGIP_FAILED);
    check_message(&error, "unknown RRD dataset");
    assert(!sample && lab.calls == 0);

    const int reads = lab.calls;
    bigip_call *call = bigip_call_new(0);
    bigip_call_cancel(call);
    assert(bigip_driver_rrd_history(driver, NULL, &query, call, &sample, &error) == BIGIP_FAILED);
    check_message(&error, "bigip.wait.cancelled");
    assert(!sample && lab.calls == reads);
    bigip_call_free(call);

    lab.change_after_rrd = true;
    assert(bigip_driver_rrd_history(driver, NULL, &query, NULL, &sample, &error) == BIGIP_FAILED);
    check_message(&error, "bigip.device.identity-changed");
    assert(!sample && lab.rrd_reads == 1);

    lab.change_after_rrd = false;
    assert(bigip_driver_rrd_history(driver, NULL, &query, NULL, &sample, &error) == BIGIP_SUCCEEDED);
    assert(sample && !error && lab.rrd_reads == 2);
    bigip_driver_free(driver);
    assert(lab.releases == 1);

    bigip_rrd_info info;
    bigip_rrd_row row;
    assert(!bigip_rrd_sample_info(NULL, &info) && !bigip_rrd_sample_info(sample, NULL));
    assert(bigip_rrd_sample_info(sample, &info) && info.count == 2);
    assert(info.device.member.length == 13 && memcmp(info.device.member.data, "machineId:lab", 13) == 0);
    assert(info.columns[0].length == 10 && memcmp(info.columns[0].data, "Rtmmmemory", 10) == 0);
    assert(info.query.dataset == BIGIP_RRD_MEMORY && info.query.start == query.start && info.query.end == query.end);
    assert(info.query.resolution == 30 && info.read_started_at_ms > 0);
    assert(info.observed_step_seconds.present && info.observed_step_seconds.value == 60);
    assert(!bigip_rrd_sample_row(sample, info.count, &row) && !bigip_rrd_sample_row(sample, 0, NULL));
    assert(bigip_rrd_sample_row(sample, 0, &row) && row.unix_seconds == 1700000040);
    assert(row.values[0].present && row.values[0].value == 0 && !row.values[1].present);
    assert(bigip_rrd_sample_row(sample, 1, &row));
    bigip_rrd_sample_free(sample);
    bigip_rrd_sample_free(NULL);
    assert(row.unix_seconds == 1700000100 && row.values[0].value == 90 && row.values[1].value == 25.25);
}

static const char NATIVE_RRD[] = "RRD\0" "0003\0snapshot";
static const char NATIVE_RRD_DIGEST[] =
    "bdded778bbdfb47a8e0576ce23a7f72a84694d1b01f50071820b93d3594a7426";

static bigip_bytes rrd_bytes(const char *text, size_t length) {
    return (bigip_bytes){(const uint8_t *)text, length};
}

static bigip_rrd_origin archive_origin(const char *boot) {
    return (bigip_rrd_origin){
        rrd_bytes("east", 4), {rrd_bytes("machineId:lab", 13), rrd_bytes("21.1.0.4", 8), rrd_bytes("0.0.3", 5)},
        rrd_bytes(boot, strlen(boot))
    };
}

typedef struct {
    unsigned reads;
    unsigned copies;
    bool reboot;
    bool repeat;
    bool wrong_digest;
} archive_fixture;

static bool archive_observe(void *context, bigip_rrd_origin_answer *answer) {
    archive_fixture *fixture = context;
    char boot[] = "boot-1";
    if (++fixture->reads == 2 && fixture->reboot) boot[5] = '2';
    const bigip_rrd_origin found = archive_origin(boot);
    assert(bigip_rrd_origin_active(answer));
    assert(bigip_rrd_origin_set(answer, &found));
    boot[0] = 'x'; // The callback output must own a copy of the receipt text.
    return true;
}

static bool archive_copy(void *context, const bigip_rrd_origin *expected,
                        bigip_rrd_dataset dataset, size_t limit, bigip_rrd_transfer *transfer) {
    archive_fixture *fixture = context;
    ++fixture->copies;
    assert(dataset == BIGIP_RRD_CONNECTIONS && expected->boot_id.length == 6);
    assert(!memcmp(expected->boot_id.data, "boot-1", 6));
    assert(bigip_rrd_transfer_active(transfer));
    assert(bigip_rrd_transfer_write(transfer, rrd_bytes(NATIVE_RRD, 9)));
    const size_t length = sizeof(NATIVE_RRD) - 1;
    assert(bigip_rrd_transfer_write(transfer, rrd_bytes(NATIVE_RRD + 9, length - 9)) == (limit == length));
    char digest[] = "bdded778bbdfb47a8e0576ce23a7f72a84694d1b01f50071820b93d3594a7426";
    if (fixture->wrong_digest) digest[0] = 'a';
    const bigip_rrd_receipt receipt = {
        *expected, dataset, BIGIP_RRD_IMMUTABLE_SNAPSHOT, length, rrd_bytes(digest, 64)
    };
    assert(bigip_rrd_transfer_finish(transfer, &receipt) == (limit == length));
    assert(!bigip_rrd_transfer_active(transfer));
    if (fixture->repeat) assert(!bigip_rrd_transfer_finish(transfer, &receipt));
    digest[0] = 'x';
    return true;
}

static void check_raw_rrd_archive(void) {
    device lab = {0};
    const bigip_exchange *exchange = bigip_exchange_new(send_request, &lab, release_device, NULL);
    assert(exchange);
    bigip_driver *driver = rest_driver(exchange);
    bigip_exchange_free(exchange);
    bigip_drivers *drivers = bigip_drivers_new();
    assert(bigip_drivers_add(drivers, "east", driver, NULL) == BIGIP_SUCCEEDED);
    bigip_adaptor *adaptor = NULL;
    assert(bigip_adaptor_open(drivers, NULL, NULL, &adaptor, NULL) == BIGIP_SUCCEEDED);
    bigip_device *target = NULL;
    assert(bigip_adaptor_device(adaptor, "east", &target, NULL) == BIGIP_SUCCEEDED);
    bigip_drivers_free(drivers);
    bigip_driver_free(driver);
    bigip_adaptor_free(adaptor);

    archive_fixture fixture = {0};
    const bigip_rrd_provider provider = {&fixture, archive_observe, archive_copy};
    const bigip_rrd_origin expected = archive_origin("boot-1");
    const size_t length = sizeof(NATIVE_RRD) - 1;
    bigip_rrd_archive *archive = NULL;
    bigip_error *error = NULL;
    bigip_call *call = bigip_call_new(0);
    bigip_call_cancel(call);
    assert(bigip_device_rrd_archive(target, &expected, BIGIP_RRD_CONNECTIONS, length,
                                    &provider, call, &archive, &error) == BIGIP_FAILED);
    check_message(&error, "bigip.wait.cancelled");
    assert(!archive && fixture.reads == 0 && fixture.copies == 0);
    bigip_call_free(call);

    const bigip_rrd_origin wrong = archive_origin("wrong-boot");
    assert(bigip_device_rrd_archive(target, &wrong, BIGIP_RRD_CONNECTIONS, length,
                                    &provider, NULL, &archive, &error) == BIGIP_FAILED);
    check_message(&error, "bigip.device.identity-changed");
    assert(!archive && fixture.reads == 1 && fixture.copies == 0);

    const char *reasons[] = {
        "bigip.rrd.archive-size", "bigip.device.identity-changed",
        "bigip.rrd.archive-provider", "bigip.rrd.archive-receipt"
    };
    for (size_t i = 0; i < sizeof(reasons) / sizeof(*reasons); ++i) {
        fixture = (archive_fixture){.reboot = i == 1, .repeat = i == 2, .wrong_digest = i == 3};
        assert(bigip_device_rrd_archive(target, &expected, BIGIP_RRD_CONNECTIONS, length - (i == 0),
                                        &provider, NULL, &archive, &error) == BIGIP_FAILED);
        check_message(&error, reasons[i]);
        assert(!archive && fixture.copies == 1);
    }

    fixture = (archive_fixture){0};
    call = bigip_call_new(0);
    assert(bigip_device_rrd_archive(target, &expected, BIGIP_RRD_CONNECTIONS, length,
                                    &provider, call, &archive, &error) == BIGIP_SUCCEEDED);
    assert(archive && !error && fixture.reads == 2 && fixture.copies == 1 && lab.calls == 0);
    bigip_call_free(call);
    bigip_device_free(target);
    assert(lab.releases == 1);
    bigip_rrd_receipt receipt;
    assert(bigip_rrd_archive_receipt(archive, &receipt) && receipt.length == length);
    assert(receipt.sha256.length == 64 && !memcmp(receipt.sha256.data, NATIVE_RRD_DIGEST, 64));
    const bigip_bytes bytes = bigip_rrd_archive_bytes(archive);
    assert(bytes.length == length && !memcmp(bytes.data, NATIVE_RRD, length));
    bigip_rrd_archive_free(archive);
}

int main(void) {
    check_log_evidence();
    check_driver();
    check_requests();
    check_connection_lookup();
    check_rrd_history();
    check_raw_rrd_archive();

    device lab = {.behaviour = IS_OFFLINE};
    char *problem = NULL;
    assert(!bigip_exchange_new(NULL, &lab, release_device, &problem) && lab.releases == 0);
    assert(problem && strstr(problem, "missing function of a REST driver"));
    bigip_parse_error_free(problem);
    bigip_error *error = NULL;
    bigip_connection *connection = NULL;
    assert(bigip_connection_exchange(NULL, &connection, &error) == BIGIP_FAILED);
    check_message(&error, "bigip.");
    bigip_exchange_free(NULL);
}
