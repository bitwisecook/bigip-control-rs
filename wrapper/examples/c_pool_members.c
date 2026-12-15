// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(int argc, char **argv) {
    const char *host = getenv("BIGIP_HOST");
    const char *username = getenv("BIGIP_USERNAME");
    const char *password = getenv("BIGIP_PASSWORD");
    if (argc != 2 || !host || !username || !password) {
        fputs("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified pool path\n", stderr);
        return EXIT_FAILURE;
    }
    unsigned long port = 443;
    const char *setting = getenv("BIGIP_REST_PORT");
    if (setting) {
        char *end;
        port = strtoul(setting, &end, 10);
        if (end == setting || *end != '\0' || port == 0 || port > UINT16_MAX) {
            fputs("invalid BIGIP_REST_PORT\n", stderr);
            return EXIT_FAILURE;
        }
    }
    const char *insecure = getenv("BIGIP_REST_TEST_INSECURE");
    const bigip_rest_options options = {host, username, password, (uint16_t)port,
        strcmp(host, "127.0.0.1") == 0 && insecure && strcmp(insecure, "1") == 0};
    char *error = NULL;
    const bigip_session *session = bigip_session_open_rest(&options, &error);
    const bigip_pool_members *members = NULL;
    if (session) {
        members = bigip_session_pool_members(session, argv[1], &error);
        bigip_session_free(session);
    }
    if (bigip_pool_members_state(members) != BIGIP_READ_PRESENT) {
        fprintf(stderr, "%s\n", error ? error : "Cannot establish pool membership");
        bigip_parse_error_free(error);
        bigip_pool_members_free(members);
        return EXIT_FAILURE;
    }
    for (size_t index = 0; index < bigip_pool_members_count(members); ++index) {
        bigip_pool_member member;
        if (!bigip_pool_members_at(members, index, &member)) {
            bigip_pool_members_free(members);
            return EXIT_FAILURE;
        }
        if (!member.endpoint) {
            printf("%s -\n", member.name);
            continue;
        }
        printf("%s %s ", member.name, member.endpoint->address);
        if (member.endpoint->has_route_domain) printf("%" PRIu32, member.endpoint->route_domain);
        else putchar('-');
        if (member.endpoint->port_spelling) printf(" %u\n", (unsigned)member.endpoint->port);
        else puts(" -");
    }
    bigip_pool_members_free(members);
    return EXIT_SUCCESS;
}
