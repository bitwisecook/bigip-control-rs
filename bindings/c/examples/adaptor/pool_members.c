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
    const bool with_monitor = argc == 3 && strcmp(argv[2], "--with-monitor") == 0;
    if ((argc != 2 && !with_monitor) || !host || !username || !password) {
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
        members = with_monitor
            ? bigip_session_pool_configuration(session, argv[1], &error)
            : bigip_session_pool_members(session, argv[1], &error);
        bigip_session_free(session);
    }
    if (bigip_pool_members_state(members) != BIGIP_READ_PRESENT) {
        fprintf(stderr, "%s\n", error ? error : "Cannot establish pool membership");
        bigip_parse_error_free(error);
        bigip_pool_members_free(members);
        return EXIT_FAILURE;
    }
    bigip_pool_policy policy;
    if (with_monitor && !bigip_pool_monitor_policy(members, &policy)) {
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
    if (with_monitor) {
        switch (policy.mode) {
        case BIGIP_MONITOR_INHERIT: puts("policy inherit"); break;
        case BIGIP_MONITOR_DISABLED: puts("policy disabled"); break;
        case BIGIP_MONITOR_ALL_OF: puts("policy all_of"); break;
        case BIGIP_MONITOR_AT_LEAST: printf("policy at_least:%zu\n", policy.minimum); break;
        }
        const char *revision = bigip_pool_members_revision(members);
        if (!revision) {
            bigip_pool_members_free(members);
            return EXIT_FAILURE;
        }
        printf("revision %s\n", revision);
        for (size_t index = 0; index < policy.monitor_count; ++index) {
            const char *monitor = bigip_pool_monitor_at(members, index);
            if (!monitor) {
                bigip_pool_members_free(members);
                return EXIT_FAILURE;
            }
            printf("monitor %s\n", monitor);
        }
    }
    bigip_pool_members_free(members);
    return EXIT_SUCCESS;
}
