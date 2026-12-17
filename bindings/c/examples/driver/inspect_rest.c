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

static uint16_t https_port(void) {
    const char *input = getenv("BIGIP_REST_PORT");
    if (!input) return 443;
    char *end;
    const unsigned long port = strtoul(input, &end, 10);
    if (end == input || *end != '\0' || port == 0 || port > UINT16_MAX) fail("Invalid BIGIP_REST_PORT", NULL);
    return (uint16_t)port;
}

int main(int argc, char **argv) {
    if (argc < 3) fail("usage: c_inspect_rest GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]", NULL);
    bigip_rest_request request = {.route = argv[2]};
    if (strcmp(argv[1], "GET") == 0) request.method = BIGIP_REST_GET;
    else if (strcmp(argv[1], "HEAD") == 0) request.method = BIGIP_REST_HEAD;
    else if (strcmp(argv[1], "OPTIONS") == 0) request.method = BIGIP_REST_OPTIONS;
    else fail("Unsupported REST inspection method", NULL);

    const char **keys = calloc((size_t)argc, sizeof *keys);
    bigip_rest_query *query = calloc((size_t)argc, sizeof *query);
    if (!keys || !query) fail("Cannot allocate request arguments", NULL);
    int index = 3;
    for (; index < argc && strcmp(argv[index], "--") != 0; ++index) {
        keys[request.parameter_count++] = argv[index];
    }
    for (++index; index < argc; ++index) {
        char *equals = strchr(argv[index], '=');
        if (!equals || equals == argv[index]) fail("Supply query arguments as NAME=VALUE", NULL);
        *equals = '\0';
        for (size_t i = 0; i < request.query_count; ++i) {
            if (strcmp(query[i].name, argv[index]) == 0) fail("Duplicate query argument", NULL);
        }
        query[request.query_count++] = (bigip_rest_query){argv[index], equals + 1};
    }
    request.parameters = keys;
    request.query = query;
    const char *host = required_env("BIGIP_HOST");
    const char *insecure = getenv("BIGIP_REST_TEST_INSECURE");
    const bigip_rest_options options = {
        .host = host, .username = required_env("BIGIP_USERNAME"),
        .password = required_env("BIGIP_PASSWORD"), .port = https_port(),
        .insecure = strcmp(host, "127.0.0.1") == 0 && insecure && strcmp(insecure, "1") == 0,
    };
    char *error = NULL;
    const bigip_session *session = bigip_session_open_rest(&options, &error);
    if (!session) fail("Cannot open REST session", error);
    const bigip_rest_response *reply = bigip_session_inspect_rest(session, &request, &error);
    bigip_session_free(session);
    free(query);
    free(keys);
    if (!reply) fail("Cannot inspect BIG-IP REST route", error);

    printf("HTTP %u\n", (unsigned)bigip_rest_response_status(reply));
    for (size_t i = 0; i < bigip_rest_response_header_count(reply); ++i) {
        bigip_rest_header header;
        if (bigip_rest_response_header(reply, i, &header)) {
            fwrite(header.name.data, 1, header.name.length, stdout);
            fputs(": ", stdout);
            if (header.value.length) fwrite(header.value.data, 1, header.value.length, stdout);
            putchar('\n');
        }
    }
    putchar('\n');
    const bigip_bytes body = bigip_rest_response_body(reply);
    if (body.length) fwrite(body.data, 1, body.length, stdout);
    bigip_rest_response_free(reply);
    return ferror(stdout) ? EXIT_FAILURE : EXIT_SUCCESS;
}
