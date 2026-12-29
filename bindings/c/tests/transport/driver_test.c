// SPDX-License-Identifier: MIT

#include <c/bigip.h>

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
    "%24select=destination%2CfullPath%2Cgeneration%2Cname%2Cpartition%2Cpool"
    "&%24filter=partition%20eq%20Common&%24top=3&%24skip=0";

typedef enum { ANSWERS, GIVES_NO_STATUS, IS_OFFLINE } behaviour;

// A device in memory that has one monitor.
typedef struct {
    behaviour behaviour;
    int calls;
    int releases;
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
    if (strcmp(request->target, "/mgmt/tm/cm/device") == 0) return add_text(answer, MACHINE);
    if (strcmp(request->target, INVENTORY) == 0) {
        assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
        return add_text(answer, "{\"kind\":\"tm:ltm:monitor:http:httpcollectionstate\","
                        "\"totalItems\":1,\"items\":[{\"name\":\"probe\",\"partition\":\"Common\","
                        "\"fullPath\":\"/Common/probe\",\"generation\":12,\"interval\":5}]}");
    }
    if (strcmp(request->target, POOLS) == 0) {
        assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
        return add_text(answer, "{\"kind\":\"tm:ltm:pool:poolcollectionstate\","
                        "\"totalItems\":1,\"items\":[{\"name\":\"back\",\"partition\":\"Common\","
                        "\"fullPath\":\"/Common/back\",\"generation\":42,\"description\":\"backend\"}]}");
    }
    if (strcmp(request->target, LISTENERS) == 0) {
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

int main(void) {
    check_driver();
    check_requests();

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
