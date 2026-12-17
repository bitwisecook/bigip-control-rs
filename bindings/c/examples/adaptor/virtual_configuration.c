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
    const bool tmsh = argc == 3 && strcmp(argv[2], "--tmsh") == 0;
    if ((argc != 2 && !tmsh) || !host || !username || !password) {
        fputs("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified virtual-server path\n", stderr);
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
    const bigip_session *session = tmsh ? bigip_session_open_tmsh_rest(&options, &error)
                                       : bigip_session_open_rest(&options, &error);
    if (!session) {
        fprintf(stderr, "%s\n", error ? error : "Cannot open the REST session");
        bigip_parse_error_free(error);
        return EXIT_FAILURE;
    }
    const bigip_virtual_read *read = bigip_session_virtual_configuration(session, argv[1], &error);
    bigip_session_free(session);
    bigip_virtual_configuration configuration;
    const char *revision = bigip_virtual_read_revision(read);
    if (!revision || bigip_virtual_read_state(read) != BIGIP_READ_PRESENT ||
        !bigip_virtual_read_configuration(read, &configuration)) {
        fprintf(stderr, "%s\n", error ? error : "Cannot establish virtual configuration");
        bigip_parse_error_free(error);
        bigip_virtual_read_free(read);
        return EXIT_FAILURE;
    }
    const bigip_endpoint *destination = configuration.destination;
    printf("%s ", destination->address);
    if (destination->has_route_domain) printf("%" PRIu32 " ", destination->route_domain);
    else printf("- ");
    if (destination->port_spelling) printf("%u ", (unsigned int)destination->port);
    else printf("- ");
    printf("%s\npool %s\n", revision, configuration.pool ? configuration.pool : "-");
    for (size_t index = 0; index < configuration.rule_count; ++index) {
        printf("rule %s\n", bigip_virtual_read_rule_at(read, index));
    }
    bigip_virtual_read_free(read);
    return EXIT_SUCCESS;
}
