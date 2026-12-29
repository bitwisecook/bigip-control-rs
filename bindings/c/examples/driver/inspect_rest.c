// SPDX-License-Identifier: MIT

// Read any route of iControl REST, and show the status, the headers and the body.
//
// The program accepts only GET, HEAD and OPTIONS, so it changes nothing. Set BIGIP_HOST,
// BIGIP_USERNAME and BIGIP_PASSWORD.
//
//   ./inspect_rest GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend -- '$select=name'

#include "../connect.h"

int main(int argc, char **argv) {
    if (argc < 3) stop("usage: c_inspect_rest GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]");
    // Only methods that read are permitted.
    bigip_rest_request request = {.route = argv[2]};
    if (strcmp(argv[1], "GET") == 0) request.method = BIGIP_REST_GET;
    else if (strcmp(argv[1], "HEAD") == 0) request.method = BIGIP_REST_HEAD;
    else if (strcmp(argv[1], "OPTIONS") == 0) request.method = BIGIP_REST_OPTIONS;
    else stop("Unsupported REST inspection method");

    // Get the keys for the template, and the query parameters after "--".
    const char **keys = calloc((size_t)argc, sizeof *keys);
    bigip_rest_query *query = calloc((size_t)argc, sizeof *query);
    if (!keys || !query) stop("Cannot allocate request arguments");
    int index = 3;
    for (; index < argc && strcmp(argv[index], "--") != 0; ++index) {
        keys[request.parameter_count++] = argv[index];
    }
    for (++index; index < argc; ++index) {
        char *equals = strchr(argv[index], '=');
        if (!equals || equals == argv[index]) stop("Supply query arguments as NAME=VALUE");
        *equals = '\0';
        for (size_t i = 0; i < request.query_count; ++i) {
            if (strcmp(query[i].name, argv[index]) == 0) stop("Duplicate query argument");
        }
        query[request.query_count++] = (bigip_rest_query){argv[index], equals + 1};
    }
    request.parameters = keys;
    request.query = query;
    // Send the request. The library puts the keys in the route, and escapes them.
    bigip_driver *driver = open_rest();
    bigip_providers *providers = open_providers();
    bigip_rest_response *reply = NULL;
    bigip_error *error = NULL;
    check(bigip_driver_inspect_rest(driver, providers, &request, NULL, &reply, &error), &error);
    bigip_providers_free(providers);
    bigip_driver_free(driver);
    free(query);
    free(keys);

    // Show the reply. The body has the original bytes of the device.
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
