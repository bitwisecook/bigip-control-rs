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

typedef enum { ANSWERS, REFUSES, SHOWS_THE_SECRET, GIVES_NO_STATUS, IS_OFFLINE } behaviour;

// A device in memory that has one monitor.
typedef struct {
    behaviour behaviour;
    bool changed;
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
    if (strcmp(request->method, "PATCH") == 0) {
        static const char BODY[] = "{\"password\":\"sentinel-hunter2\"}";
        assert(request->body.length == strlen(BODY) && memcmp(request->body.data, BODY, strlen(BODY)) == 0);
        if (lab->behaviour == REFUSES) {
            return bigip_rest_answer_set_status(answer, 400) && add_text(answer, "{\"code\":400,\"message\":\"") &&
                   add_text(answer, SECRET) && add_text(answer, " is not valid\"}");
        }
        lab->changed = true;
    } else {
        assert(strcmp(request->method, "GET") == 0 && request->body.length == 0);
    }
    const char *shown = lab->behaviour == SHOWS_THE_SECRET ? SECRET : "$M$ab$sealed";
    return add_text(answer, MONITOR) &&
           (!lab->changed || (add_text(answer, ",\"password\":\"") && add_text(answer, shown) && add_text(answer, "\""))) &&
           add_text(answer, "}");
}

static bool give_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    (void)context;
    return strcmp(lookup->location, "checkout-probe") != 0 || bigip_secret_answer_set(answer, SECRET, strlen(SECRET));
}

static void check_message(char **error, const char *expected) {
    assert(*error && strstr(*error, expected) && !strstr(*error, SECRET));
    bigip_parse_error_free(*error);
    *error = NULL;
}

static void check_session(void) {
    device lab = {0};
    char *error = NULL;
    const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, &lab, release_device, &error);
    const bigip_session *session = bigip_session_open_driver(driver, &error);
    assert(driver && session && !error);
    bigip_rest_driver_free(driver); // the session shares it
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

static void check_reply(const bigip_rest_driver *driver, const char *request, const char *expected) {
    char *reply = bigip_rest_driver_invoke(driver, request);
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
    const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, &lab, release_device, NULL);
    check_reply(driver, READ, "\"status\":200");
    // A driver that does not say that it verifies the appliance gets no secret.
    check_reply(driver, WRITE, "does not verify the certificate of the appliance");
    assert(!lab.changed);
    bigip_rest_driver_set_verifies_tls(driver, true);
    check_reply(driver, WRITE, "{\"result\":{\"state\":\"encrypted\"}");
    check_reply(driver, "{\"version\":1,\"operation\":\"declared_apply\",\"input\":{}}", "invalid_request");
    check_reply(driver, "sentinel-hunter2", "invalid_request");
    lab.behaviour = REFUSES;
    check_reply(driver, WRITE, "\"reason\":\"refused\"");
    lab.behaviour = IS_OFFLINE;
    check_reply(driver, READ, "the function of the driver failed");
    assert(!bigip_rest_driver_invoke(driver, NULL) && !bigip_rest_driver_invoke(NULL, READ));
    bigip_rest_driver_free(driver);
    assert(lab.releases == 1);
}

static void write_fails(const bigip_writer *writer, const char *secret, bigip_secret_reason expected) {
    const bigip_secret_field field = {"ltm monitor http", "/Common/probe", "password"};
    const bigip_secret_token token = {secret, NULL, NULL};
    bigip_secret_reason reason = BIGIP_SECRET_OK;
    char *error = NULL;
    assert(!bigip_write_secret(writer, &field, &token, &reason, &error) && reason == expected);
    check_message(&error, "");
}

static void check_writer(void) {
    device lab = {0};
    char *error = NULL;
    const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, &lab, release_device, &error);
    const bigip_secret_resolver *secrets = bigip_secret_resolver_new(give_secret, NULL, NULL, &error);
    const bigip_writer *writer = bigip_writer_open_driver(driver, secrets, &error);
    const bigip_writer *bare = bigip_writer_open_driver(driver, NULL, &error);
    assert(writer && bare && !error);
    write_fails(writer, "checkout-probe", BIGIP_SECRET_NOT_WRITTEN);
    assert(!lab.changed);
    bigip_rest_driver_set_verifies_tls(driver, true);
    bigip_rest_driver_free(driver);
    bigip_secret_resolver_free(secrets);

    write_fails(bare, "checkout-probe", BIGIP_SECRET_NO_RESOLVER);
    write_fails(writer, "absent", BIGIP_SECRET_NOT_FOUND);
    lab.behaviour = REFUSES;
    write_fails(writer, "checkout-probe", BIGIP_SECRET_REFUSED);
    assert(!lab.changed);
    lab.behaviour = SHOWS_THE_SECRET;
    write_fails(writer, "checkout-probe", BIGIP_SECRET_NOT_ENCRYPTED);
    lab.behaviour = ANSWERS;
    const bigip_secret_field field = {"ltm monitor http", "/Common/probe", "password"};
    const bigip_secret_token token = {"checkout-probe", NULL, NULL};
    assert(bigip_write_secret(writer, &field, &token, NULL, &error) == BIGIP_SECRET_STATE_ENCRYPTED && !error);

    bigip_writer_free(bare);
    assert(lab.releases == 0);
    bigip_writer_free(writer);
    assert(lab.releases == 1);
}

int main(void) {
    check_session();
    check_requests();
    check_writer();

    device lab = {.behaviour = IS_OFFLINE};
    char *error = NULL;
    assert(!bigip_rest_driver_new(NULL, &lab, release_device, &error) && lab.releases == 0);
    check_message(&error, "missing function of a REST driver");
    assert(!bigip_session_open_driver(NULL, &error));
    check_message(&error, "missing REST driver");
    assert(!bigip_writer_open_driver(NULL, NULL, NULL));
    const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, &lab, release_device, NULL);
    assert(driver && !bigip_session_open_driver(driver, &error));
    check_message(&error, "the function of the driver failed");
    assert(!bigip_writer_open_driver(driver, NULL, &error));
    check_message(&error, "the function of the driver failed");
    bigip_rest_driver_free(driver);
    bigip_rest_driver_free(NULL);
    assert(lab.releases == 1);
}
