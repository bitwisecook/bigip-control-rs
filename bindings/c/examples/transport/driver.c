// SPDX-License-Identifier: MIT

// Reads a pool and writes a secret through a driver that uses libcurl.

#include "../secret/checked_write.h"

#include "curl_exchange.h"

static const char *required_env(const char *name) {
    const char *value = getenv(name);
    if (!value || !*value) {
        fprintf(stderr, "Set %s\n", name);
        exit(EXIT_FAILURE);
    }
    return value;
}

static int fail(const char *reason, char *error) {
    fprintf(stderr, "%s: %s\n", reason, error ? error : "The request failed");
    bigip_parse_error_free(error);
    return EXIT_FAILURE;
}

static bool print_members(const bigip_exchange *driver, const char *pool, char **error) {
    const bigip_session *session = bigip_session_open_driver(driver, error);
    if (!session) return false;
    const bigip_pool_members *members = bigip_session_pool_members(session, pool, error);
    bigip_session_free(session);
    bool present = bigip_pool_members_state(members) == BIGIP_READ_PRESENT;
    if (present) printf("%s has %zu members\n", pool, bigip_pool_members_count(members));
    bigip_pool_members_free(members);
    return present;
}

int main(int argc, char **argv) {
    if (argc != 4) {
        fputs("usage: driver POOL HTTP_MONITOR SECRET\n", stderr);
        return EXIT_FAILURE;
    }
    const char *port = getenv("BIGIP_REST_PORT");
    char *end = NULL;
    long port_number = port ? strtol(port, &end, 10) : 443;
    if (port_number < 1 || port_number > UINT16_MAX || (port && *end))
        return fail("BIGIP_REST_PORT", NULL);
    device device = {
        .host = required_env("BIGIP_HOST"), .username = required_env("BIGIP_USERNAME"),
        .password = required_env("BIGIP_PASSWORD"), .port = port_number,
    };
    device.ca_file = getenv("BIGIP_CA_FILE");
    const char *journal = required_env("BIGIP_JOURNAL");
    if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) return fail("libcurl", NULL);

    char *error = NULL;
    const bigip_exchange *driver = bigip_exchange_new(curl_driver, &device, NULL, &error);
    if (!driver) {
        curl_global_cleanup();
        return fail("driver", error);
    }
    if (!print_members(driver, argv[1], &error)) {
        bigip_exchange_free(driver);
        curl_global_cleanup();
        return fail("pool", error);
    }
    // The secret checkout-probe is in SHOP_CHECKOUT_PROBE.
    bigip_exchange_set_verifies_tls(driver, true);
    const bigip_secret_resolver *secrets = bigip_secret_resolver_env("SHOP_", &error);
    if (!secrets) {
        bigip_exchange_free(driver);
        curl_global_cleanup();
        return fail("secrets", error);
    }

    bigip_error *problem = NULL;
    bigip_connection *connection = NULL;
    bigip_connection *account = NULL;
    char authority[1024];
    int length = snprintf(authority, sizeof authority, "%s:%ld", device.host, device.port);
    int status = EXIT_FAILURE;
    if (length > 0 && (size_t)length < sizeof authority &&
        bigip_connection_exchange(driver, &connection, &problem) == BIGIP_SUCCEEDED &&
        bigip_connection_with_account(connection, device.username, &account, &problem) == BIGIP_SUCCEEDED) {
        status = checked_write(account, secrets, authority, journal, "ltm/monitor/http",
                               "ltm monitor http", argv[2], "password", argv[3]);
    } else {
        fprintf(stderr, "connection: %s\n", problem ? bigip_error_message(problem) : "invalid authority");
    }
    bigip_connection_free(account);
    bigip_connection_free(connection);
    bigip_error_free(problem);
    bigip_secret_resolver_free(secrets);
    bigip_exchange_free(driver);
    curl_global_cleanup();
    return status;
}
