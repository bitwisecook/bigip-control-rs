// SPDX-License-Identifier: MIT

#include "../connect.h"

static void inspect(const bigip_driver *driver, const bigip_providers *providers, const bigip_rest_request *request,
                    const char *verb) {
    bigip_rest_response *reply = NULL;
    bigip_error *error = NULL;
    check(bigip_driver_inspect_rest(driver, providers, request, NULL, &reply, &error), &error);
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
    bigip_driver *driver = open_rest();
    bigip_providers *providers = open_providers();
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
    inspect(driver, providers, &list, "GET");
    inspect(driver, providers, &item, "GET");
    list.query = NULL;
    list.query_count = 0;
    list.method = item.method = BIGIP_REST_HEAD;
    inspect(driver, providers, &list, "HEAD");
    inspect(driver, providers, &item, "HEAD");
    list.method = item.method = BIGIP_REST_OPTIONS;
    inspect(driver, providers, &list, "OPTIONS");
    inspect(driver, providers, &item, "OPTIONS");

    bigip_providers_free(providers);
    bigip_driver_free(driver);
    return EXIT_SUCCESS;
}
