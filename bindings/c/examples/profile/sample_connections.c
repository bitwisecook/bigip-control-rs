// SPDX-License-Identifier: MIT

// Show the connections to a listener port, with the counters of the client side and the server side.
//
// The program reads a device with iControl REST. It changes nothing. Set BIGIP_HOST, BIGIP_USERNAME
// and BIGIP_PASSWORD.
//
//   ./sample_connections 443

#include "../connect.h"

#include <arpa/inet.h>
#include <inttypes.h>

static void print_text(bigip_bytes text) {
    if (text.length != 0) fwrite(text.data, 1, text.length, stdout);
}

// The device can leave a counter out. The program then shows "-".
static void print_counter(bigip_optional_counter counter) {
    if (counter.present) printf("%" PRIu64, counter.value);
    else fputs("-", stdout);
}

static bool address_text(bigip_connection_endpoint endpoint, char text[INET6_ADDRSTRLEN]) {
    const int family = endpoint.family == 4 ? AF_INET : AF_INET6;
    return inet_ntop(family, endpoint.ip_bytes, text, INET6_ADDRSTRLEN) != NULL;
}

int main(int argc, char **argv) {
    if (argc != 2) stop("usage: sample_connections LISTENER_PORT");
    // Get the port from the command line.
    char *end;
    const unsigned long listener = strtoul(argv[1], &end, 10);
    if (end == argv[1] || *end != '\0' || listener > UINT16_MAX) stop("invalid listener port");
    // Read the connections. The sample also has the identity of the device.
    bigip_driver *driver = open_rest();
    bigip_providers *providers = open_providers();
    bigip_connection_sample *sample = NULL;
    bigip_error *error = NULL;
    check(bigip_driver_sample_connections(driver, providers, (uint16_t)listener, NULL, &sample, &error), &error);
    bigip_providers_free(providers);
    bigip_driver_free(driver);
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
    // The sample can have a warning about the table.
    if (info.has_warning) {
        print_text(info.warning);
        putchar('\n');
    }

    // Show each connection: the client, the listener, the server and the counters.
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
        // A connection without a server, for example one that an iRule answers, has no origin.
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
