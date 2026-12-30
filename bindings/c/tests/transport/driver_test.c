// SPDX-License-Identifier: MIT

#include "../../bigip.h"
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

typedef enum { ANSWERS, GIVES_NO_STATUS, IS_OFFLINE } behaviour;

// A device in memory that has one monitor.
typedef struct {
    behaviour behaviour;
    int calls;
    int releases;
    int lookups;
    bool wrong_origin;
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

int main(void) {
    check_log_evidence();
    check_driver();
    check_requests();
    check_connection_lookup();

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
