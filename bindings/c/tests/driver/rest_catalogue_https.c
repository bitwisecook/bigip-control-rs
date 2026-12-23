// SPDX-License-Identifier: MIT

#define _POSIX_C_SOURCE 200809L
#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static bool equal(bigip_bytes bytes, const char *text) {
    return bytes.length == strlen(text) && memcmp(bytes.data, text, bytes.length) == 0;
}

static bool check(const bigip_rest_response *response, bool head) {
    const uint8_t expected[] = {' ', 0, 255, '\n'};
    const bigip_bytes body = bigip_rest_response_body(response);
    if (bigip_rest_response_status(response) != (head ? 403 : 200) ||
        body.length != (head ? 0 : sizeof(expected)) ||
        (!head && memcmp(body.data, expected, sizeof(expected)) != 0)) {
        return false;
    }
    const char *values[] = {"first", "second"};
    size_t seen = 0;
    for (size_t index = 0; index < bigip_rest_response_header_count(response); ++index) {
        bigip_rest_header header;
        if (!bigip_rest_response_header(response, index, &header)) return false;
        if (equal(header.name, "x-fixture")) {
            if (seen == 2 || !equal(header.value, values[seen])) return false;
            ++seen;
        }
    }
    return seen == 2;
}

static bool inspect(const bigip_driver *driver, const bigip_providers *providers, char *line) {
    size_t count = 0;
    for (const char *cursor = line; *cursor; ++cursor) {
        if (*cursor == '\t') ++count;
    }
    if (count < 2) return false;
    count -= 2;
    const char **parameters = calloc(count + 1, sizeof(*parameters));
    if (!parameters) return false;
    char *next = NULL;
    const char *probe = strtok_r(line, "\t\n", &next);
    const char *verb = strtok_r(NULL, "\t\n", &next);
    const char *route = strtok_r(NULL, "\t\n", &next);
    if (!probe || !verb || !route) {
        free(parameters);
        return false;
    }
    for (size_t index = 0; index < count; ++index) {
        parameters[index] = strtok_r(NULL, "\t\n", &next);
    }
    const bigip_rest_query query[] = {{"$select", "fullPath,generation"}, {"name", "a & b"}, {"probe", probe}};
    const bigip_rest_method method = strcmp(verb, "GET") == 0 ? BIGIP_REST_GET :
        strcmp(verb, "HEAD") == 0 ? BIGIP_REST_HEAD : BIGIP_REST_OPTIONS;
    const bigip_rest_request request = {
        .route = route, .parameters = parameters, .parameter_count = count,
        .query = query, .query_count = sizeof(query) / sizeof(*query), .method = method,
    };
    bigip_error *error = NULL;
    bigip_rest_response *response = NULL;
    const bool success =
        bigip_driver_inspect_rest(driver, providers, &request, NULL, &response, &error) == BIGIP_SUCCEEDED && check(response, method == BIGIP_REST_HEAD);
    if (success) puts(probe);
    else fprintf(stderr, "%s %s: %s\n", verb, route, error ? bigip_error_message(error) : "unexpected response");
    bigip_rest_response_free(response);
    bigip_error_free(error);
    free(parameters);
    return success;
}

static bool give_password(void *context, const char *authority, const char *account, bigip_secret_answer *answer) {
    (void)context;
    (void)authority;
    return strcmp(account, "reader") == 0 && bigip_secret_answer_set(answer, "fixture", strlen("fixture"));
}

int main(void) {
    const char *port = getenv("BIGIP_REST_FIXTURE_PORT");
    char authority[64];
    if (!port || snprintf(authority, sizeof authority, "127.0.0.1:%s", port) >= (int)sizeof authority) return EXIT_FAILURE;
    bigip_providers *providers = bigip_providers_in_memory();
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    if (!bigip_providers_set_credentials(providers, give_password, NULL, NULL) ||
        bigip_connection_https(authority, "reader", &(bigip_tls_options){.insecure_skip_verify = true}, &connection, &error) != BIGIP_SUCCEEDED ||
        bigip_driver_rest(connection, &driver, &error) != BIGIP_SUCCEEDED) {
        fprintf(stderr, "%s\n", error ? bigip_error_message(error) : "cannot open the fixture driver");
        return EXIT_FAILURE;
    }
    bigip_connection_free(connection);
    char *line = NULL;
    size_t capacity = 0;
    bool success = true;
    while (success && getline(&line, &capacity, stdin) >= 0) success = inspect(driver, providers, line);
    free(line);
    bigip_driver_free(driver);
    bigip_providers_free(providers);
    return success && !ferror(stdin) ? EXIT_SUCCESS : EXIT_FAILURE;
}
