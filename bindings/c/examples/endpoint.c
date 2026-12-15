// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <inttypes.h>
#include <stdio.h>

int main(int argc, char **argv) {
    const char *source = argc > 1 ? argv[1] : "/Common/apps/[2001:db8::1%0]:any";
    char *error = NULL;
    const bigip_endpoint *endpoint = bigip_endpoint_parse(source, &error);
    if (endpoint == NULL) {
        fprintf(stderr, "%s\n", error == NULL ? "Invalid destination" : error);
        bigip_parse_error_free(error);
        return 1;
    }
    printf("%s", endpoint->address);
    if (endpoint->has_route_domain) printf(" domain=%" PRIu32, endpoint->route_domain);
    if (endpoint->port_spelling != NULL) printf(" port=%u", (unsigned)endpoint->port);
    if (endpoint->folder != NULL) printf(" folder=%s", endpoint->folder);
    putchar('\n');
    bigip_endpoint_free(endpoint);
    return 0;
}
