// SPDX-License-Identifier: MIT

#include "../../bigip.h"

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
    assert(strcmp(request->target, "/mgmt/tm/ltm/monitor/http/~Common~probe") == 0);
    assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
    return add_text(answer, MONITOR) && add_text(answer, "}");
}

static void check_message(char **error, const char *expected) {
    assert(*error && strstr(*error, expected) && !strstr(*error, SECRET));
    bigip_parse_error_free(*error);
    *error = NULL;
}

static void check_session(void) {
    device lab = {0};
    char *error = NULL;
    const bigip_exchange *driver = bigip_exchange_new(send_request, &lab, release_device, &error);
    const bigip_session *session = bigip_session_open_driver(driver, &error);
    assert(driver && session && !error);
    bigip_exchange_free(driver); // the session shares it
    assert(lab.calls > 0 && lab.releases == 0);

    const bigip_rest_request request = {"/mgmt/tm/sys/version", NULL, 0, NULL, 0, BIGIP_REST_GET};
    const bigip_rest_response *response = bigip_session_inspect_rest(session, &request, &error);
    assert(response && !error && bigip_rest_response_status(response) == 200);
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

    lab.behaviour = IS_OFFLINE;
    assert(!bigip_session_inspect_rest(session, &request, &error));
    check_message(&error, "the function of the driver failed");
    lab.behaviour = GIVES_NO_STATUS;
    assert(!bigip_session_inspect_rest(session, &request, &error));
    check_message(&error, "the function of the driver gave no HTTP status");
    bigip_session_free(session);
    assert(lab.releases == 1);
}

static void check_reply(const bigip_exchange *driver, const char *request, const char *expected) {
    char *reply = bigip_exchange_invoke(driver, request);
    assert(reply && strstr(reply, expected) && !strstr(reply, SECRET));
    bigip_parse_error_free(reply);
}

static void check_requests(void) {
    static const char READ[] = "{\"version\":1,\"operation\":\"rest_inspect\",\"input\":"
                               "{\"method\":\"GET\",\"route\":\"/mgmt/tm/sys/version\"}}";
    static const char WRITE[] = "{\"version\":1,\"operation\":\"secret_write\",\"input\":{\"target\":"
        "{\"component\":\"ltm monitor http\",\"object\":\"/Common/probe\",\"field\":\"password\"},"
        "\"token\":{\"secret\":\"checkout-probe\"},\"value\":\"sentinel-hunter2\"}}";
    device lab = {0};
    const bigip_exchange *driver = bigip_exchange_new(send_request, &lab, release_device, NULL);
    check_reply(driver, READ, "\"status\":200");
    const int reads = lab.calls;
    check_reply(driver, WRITE, "bigip.protocol.invalid-request");
    assert(lab.calls == reads);
    check_reply(driver, "sentinel-hunter2", "bigip.protocol.invalid-request");
    lab.behaviour = IS_OFFLINE;
    check_reply(driver, READ, "the function of the driver failed");
    assert(!bigip_exchange_invoke(driver, NULL) && !bigip_exchange_invoke(NULL, READ));
    bigip_exchange_free(driver);
    assert(lab.releases == 1);
}

int main(void) {
    check_session();
    check_requests();

    device lab = {.behaviour = IS_OFFLINE};
    char *error = NULL;
    assert(!bigip_exchange_new(NULL, &lab, release_device, &error) && lab.releases == 0);
    check_message(&error, "missing function of a REST driver");
    assert(!bigip_session_open_driver(NULL, &error));
    check_message(&error, "missing REST driver");
    assert(!bigip_writer_open_driver(NULL, NULL, NULL));
    const bigip_exchange *driver = bigip_exchange_new(send_request, &lab, release_device, NULL);
    assert(driver && !bigip_session_open_driver(driver, &error));
    check_message(&error, "the function of the driver failed");
    assert(!bigip_writer_open_driver(driver, NULL, &error));
    check_message(&error, "the function of the driver failed");
    bigip_exchange_free(driver);
    bigip_exchange_free(NULL);
    assert(lab.releases == 1);
}
