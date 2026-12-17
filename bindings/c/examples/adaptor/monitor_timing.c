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
        fputs("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified TCP monitor path\n", stderr);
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
    if (!session) {
        fprintf(stderr, "%s\n", error ? error : "Cannot open the REST session");
        bigip_parse_error_free(error);
        return EXIT_FAILURE;
    }
    const bigip_monitor_read *read = bigip_session_monitor_timing(session, argv[1], &error);
    bigip_session_free(session);
    bigip_monitor_timing timing;
    const char *revision = bigip_monitor_read_revision(read);
    if (!revision || bigip_monitor_read_state(read) != BIGIP_READ_PRESENT ||
        !bigip_monitor_read_timing(read, &timing)) {
        fprintf(stderr, "%s\n", error ? error : "Cannot establish monitor timing");
        bigip_parse_error_free(error);
        bigip_monitor_read_free(read);
        return EXIT_FAILURE;
    }
    printf("%" PRIu64 " %" PRIu64 " %s\n", timing.interval, timing.timeout, revision);
    bigip_monitor_read_free(read);
    return EXIT_SUCCESS;
}
