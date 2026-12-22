// SPDX-License-Identifier: MIT

// Reads a pool and writes a secret through a driver that uses libcurl.

#include "../connect.h"
#include "../secret/checked_write.h"
#include "c/bigip/model/ltm.h"

#include "curl_exchange.h"

static void print_members(const bigip_connection *connection, const char *name) {
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    check(bigip_driver_rest(connection, &driver, &error), &error);
    bigip_device *site = open_device(driver);
    bigip_view *view = load(site, BIGIP_LTM_POOL_KIND, &name, 1);
    bigip_ltm_pool pool;
    if (!bigip_ltm_pool_of(object(site, view, BIGIP_LTM_POOL_KIND, name), &pool)) stop(name);
    size_t count = 0;
    bigip_ltm_pool_members member;
    for (size_t cursor = 0; bigip_ltm_pool_next_members(pool, &cursor, NULL, &member);) ++count;
    printf("%s has %zu members\n", name, count);
    bigip_view_free(view);
    bigip_device_free(site);
}

int main(int argc, char **argv) {
    if (argc != 4) stop("usage: driver POOL HTTP_MONITOR SECRET");
    const char *port = setting("BIGIP_REST_PORT", "443");
    char *end = NULL;
    device device = {
        .host = setting("BIGIP_HOST", NULL), .username = setting("BIGIP_USERNAME", NULL),
        .password = setting("BIGIP_PASSWORD", NULL), .port = strtol(port, &end, 10), .ca_file = getenv("BIGIP_CA_FILE"),
    };
    if (device.port < 1 || device.port > UINT16_MAX || *end) stop("BIGIP_REST_PORT is not a port");
    const char *journal = setting("BIGIP_JOURNAL", NULL);
    if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) stop("Cannot start libcurl");

    char *problem = NULL;
    const bigip_exchange *exchange = bigip_exchange_new(curl_driver, &device, NULL, &problem);
    if (!exchange) stop(problem ? problem : "Cannot make the driver");
    bigip_exchange_set_verifies_tls(exchange, true);
    bigip_error *error = NULL;
    bigip_connection *connection = NULL, *account = NULL;
    check(bigip_connection_exchange(exchange, &connection, &error), &error);
    check(bigip_connection_with_account(connection, device.username, &account, &error), &error);
    bigip_exchange_free(exchange); // the connection shares it
    print_members(account, argv[1]);

    // The secret checkout-probe is in SHOP_CHECKOUT_PROBE.
    const bigip_secret_resolver *secrets = bigip_secret_resolver_env("SHOP_", &problem);
    if (!secrets) stop(problem ? problem : "Cannot make the resolver");
    char authority[1024];
    authority_of(authority, sizeof authority, port);
    const int status = checked_write(account, secrets, authority, journal, "ltm/monitor/http",
                                     "ltm monitor http", argv[2], "password", argv[3]);
    bigip_secret_resolver_free(secrets);
    bigip_connection_free(account);
    bigip_connection_free(connection);
    curl_global_cleanup();
    return status;
}
