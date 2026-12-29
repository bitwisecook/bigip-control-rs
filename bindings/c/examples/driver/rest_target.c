// SPDX-License-Identifier: MIT

// Make the target of an iControl REST request from a template, its keys and its query.
//
// The program does not connect to a device.
//
//   ./rest_target /Common/app/pool

#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    // The keys are full paths. A member with an IPv6 address has a point before the port.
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
    // Show the target. The library changes each "/" of a path to "~", and escapes the query.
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
