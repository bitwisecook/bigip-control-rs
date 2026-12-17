// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    const char *parameters[] = {
        argc > 1 ? argv[1] : "/Common/app/pool", "/Common/2001:db8::1%7.443",
    };
    const bigip_rest_query query[] = {
        {"$select", "fullPath,generation"}, {"name", "a & b"},
    };
    const bigip_rest_request request = {
        .route = "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}",
        .parameters = parameters, .parameter_count = 2,
        .query = query, .query_count = 2,
    };
    char *error = NULL;
    char *target = bigip_rest_request_target(&request, &error);
    if (!target) {
        fprintf(stderr, "%s\n", error ? error : "Cannot bind REST route");
        bigip_parse_error_free(error);
        return EXIT_FAILURE;
    }
    puts(target);
    bigip_parse_error_free(target);
    return EXIT_SUCCESS;
}
