// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static _Noreturn void fail(const char *fallback, char *error) {
    fprintf(stderr, "%s\n", error ? error : fallback);
    bigip_parse_error_free(error);
    exit(EXIT_FAILURE);
}

static const char *required_env(const char *key) {
    const char *value = getenv(key);
    if (!value || !*value) fail(key, NULL);
    return value;
}

static void inspect(const bigip_session *session, const bigip_rest_request *request, const char *verb) {
    char *error = NULL;
    const bigip_rest_response *reply = bigip_session_inspect_rest(session, request, &error);
    if (!reply) fail("REST inspection failed", error);
    const bigip_bytes body = bigip_rest_response_body(reply);
    printf("%s %u %zu\n", verb, (unsigned)bigip_rest_response_status(reply), body.length);
    for (size_t i = 0; i < bigip_rest_response_header_count(reply); ++i) {
        bigip_rest_header header;
        if (bigip_rest_response_header(reply, i, &header)) {
            fwrite(header.name.data, 1, header.name.length, stdout);
            fputs(": ", stdout);
            if (header.value.length) fwrite(header.value.data, 1, header.value.length, stdout);
            putchar('\n');
        }
    }
    if (body.length) {
        fwrite(body.data, 1, body.length, stdout);
        putchar('\n');
    }
    bigip_rest_response_free(reply);
}

int main(int argc, char **argv) {
    const char *port_text = getenv("BIGIP_REST_PORT");
    char *end = NULL;
    long port = port_text ? strtol(port_text, &end, 10) : 443;
    if (port < 1 || port > UINT16_MAX || (port_text && *end)) fail("Invalid BIGIP_REST_PORT", NULL);
    const char *host = required_env("BIGIP_HOST");
    const bool fixture = getenv("BIGIP_REST_TEST_INSECURE") != NULL && strcmp(host, "127.0.0.1") == 0;
    const bigip_rest_options options = {
        .host = host, .username = required_env("BIGIP_USERNAME"),
        .password = required_env("BIGIP_PASSWORD"), .port = (uint16_t)port,
        .insecure = fixture,
    };
    char *error = NULL;
    const bigip_session *session = bigip_session_open_rest(&options, &error);
    if (!session) fail("Cannot open REST session", error);

    const bigip_rest_query list_query[] = {
        {"$select", "name,partition,destination,pool"}, {"$top", "10"},
    };
    const char *key = argc > 1 ? argv[1] : "/Common/checkout";
    bigip_rest_request list = {
        .route = "/mgmt/tm/ltm/virtual", .query = list_query, .query_count = 2,
        .method = BIGIP_REST_GET,
    };
    bigip_rest_request item = {
        .route = "/mgmt/tm/ltm/virtual/{resource-id}", .parameters = &key, .parameter_count = 1,
        .method = BIGIP_REST_GET,
    };
    inspect(session, &list, "GET");
    inspect(session, &item, "GET");
    list.query = NULL;
    list.query_count = 0;
    list.method = item.method = BIGIP_REST_HEAD;
    inspect(session, &list, "HEAD");
    inspect(session, &item, "HEAD");
    list.method = item.method = BIGIP_REST_OPTIONS;
    inspect(session, &list, "OPTIONS");
    inspect(session, &item, "OPTIONS");

    bigip_session_free(session);
    return EXIT_SUCCESS;
}
