// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void print_text(bigip_bytes text) {
    if (text.length != 0) fwrite(text.data, 1, text.length, stdout);
}

static void print_counter(bigip_optional_counter counter) {
    if (counter.present) printf(" %" PRIu64, counter.value);
    else fputs(" -", stdout);
}

static const char *failure(bigip_timing_status status) {
    switch (status) {
    case BIGIP_TIMING_DENIED: return "denied";
    case BIGIP_TIMING_UNAUTHENTICATED: return "unauthenticated";
    case BIGIP_TIMING_WRONG_DEVICE: return "wrong_device";
    default: return "driver_error";
    }
}

int main(int argc, char **argv) {
    const char *host = getenv("BIGIP_HOST");
    const char *username = getenv("BIGIP_USERNAME");
    const char *password = getenv("BIGIP_PASSWORD");
    if (argc != 2 || !host || !username || !password) {
        fputs("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the rule path\n", stderr);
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
    bigip_timing_status status;
    const bigip_timing_sample *sample = bigip_session_sample_rule_timing(session, argv[1], &status, &error);
    bigip_session_free(session);
    if (!sample) {
        fprintf(stderr, "%s: %s\n", failure(status), error ? error : "Cannot sample rule timing");
        bigip_parse_error_free(error);
        return EXIT_FAILURE;
    }
    bigip_timing_device device;
    if (!bigip_timing_sample_device(sample, &device)) {
        bigip_timing_sample_free(sample);
        return EXIT_FAILURE;
    }
    print_text(device.member);
    putchar(' ');
    print_text(device.version);
    putchar(' ');
    print_text(device.build);
    putchar('\n');

    const bigip_rule_timing *timing = bigip_timing_sample_rule(sample);
    bigip_bytes warning;
    if (bigip_rule_timing_warning(timing, &warning)) print_text(warning);
    else putchar('-');
    putchar('\n');
    for (size_t i = 0; i < bigip_rule_timing_event_count(timing); ++i) {
        bigip_timing_event row;
        if (!bigip_rule_timing_event(timing, i, &row)) {
            bigip_timing_sample_free(sample);
            return EXIT_FAILURE;
        }
        print_text(row.event);
        print_counter(row.executions);
        print_counter(row.min_cycles);
        print_counter(row.aborts);
        putchar('\n');
    }
    bigip_timing_sample_free(sample);
    return EXIT_SUCCESS;
}
