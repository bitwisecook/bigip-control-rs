// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <arpa/inet.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void print_text(bigip_bytes text) {
    if (text.length != 0) fwrite(text.data, 1, text.length, stdout);
}

static void print_counter(bigip_optional_counter counter) {
    if (counter.present) printf("%" PRIu64, counter.value);
    else fputs("-", stdout);
}

static const char *failure(bigip_read_status status) {
    switch (status) {
    case BIGIP_READ_DENIED: return "denied";
    case BIGIP_READ_UNAUTHENTICATED: return "unauthenticated";
    case BIGIP_READ_WRONG_DEVICE: return "wrong_device";
    default: return "driver_error";
    }
}

static bool address_text(bigip_connection_endpoint endpoint, char text[INET6_ADDRSTRLEN]) {
    const int family = endpoint.family == 4 ? AF_INET : AF_INET6;
    return inet_ntop(family, endpoint.ip_bytes, text, INET6_ADDRSTRLEN) != NULL;
}

int main(int argc, char **argv) {
    const char *host = getenv("BIGIP_HOST");
    const char *username = getenv("BIGIP_USERNAME");
    const char *password = getenv("BIGIP_PASSWORD");
    if (argc != 2 || !host || !username || !password) {
        fputs("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the listener port\n", stderr);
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
    char *end;
    const unsigned long listener = strtoul(argv[1], &end, 10);
    if (end == argv[1] || *end != '\0' || listener > UINT16_MAX) {
        fputs("invalid listener port\n", stderr);
        return EXIT_FAILURE;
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
    bigip_read_status status;
    const bigip_connection_sample *sample = bigip_session_sample_connections(
        session, (uint16_t)listener, &status, &error);
    bigip_session_free(session);
    if (!sample) {
        fprintf(stderr, "%s: %s\n", failure(status), error ? error : "Cannot sample connections");
        bigip_parse_error_free(error);
        return EXIT_FAILURE;
    }
    bigip_connection_info info;
    if (!bigip_connection_sample_info(sample, &info)) {
        bigip_connection_sample_free(sample);
        return EXIT_FAILURE;
    }
    print_text(info.device.member);
    putchar(' ');
    print_text(info.device.version);
    putchar(' ');
    print_text(info.device.build);
    putchar('\n');
    if (info.has_warning) {
        print_text(info.warning);
        putchar('\n');
    }

    for (size_t i = 0; i < info.count; ++i) {
        bigip_connection_row row;
        char client[INET6_ADDRSTRLEN], endpoint[INET6_ADDRSTRLEN];
        if (!bigip_connection_sample_row(sample, i, &row) ||
            !address_text(row.client, client) || !address_text(row.listener, endpoint)) {
            bigip_connection_sample_free(sample);
            return EXIT_FAILURE;
        }
        printf("%s ", client);
        if (row.client.has_route_domain) printf("%" PRIu32, row.client.route_domain);
        else putchar('-');
        printf(" %s %u\n", endpoint, (unsigned int)info.listener_port);
        if (row.origin.family != 0) {
            if (!address_text(row.origin, endpoint)) {
                bigip_connection_sample_free(sample);
                return EXIT_FAILURE;
            }
            printf("%s %s\n", endpoint, row.origin.has_port ? "true" : "false");
        }
        print_counter(row.client_leg.bytes_received);
        putchar(' ');
        print_counter(row.origin_leg.bytes_sent);
        putchar(' ');
        print_counter(row.origin_leg.packets_received);
        putchar('\n');
    }
    bigip_connection_sample_free(sample);
    return EXIT_SUCCESS;
}
