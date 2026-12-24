// SPDX-License-Identifier: MIT

// Write a secret to one field of an object, and make sure that the device encrypted it.
//
// The program changes the device. Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, BIGIP_JOURNAL and
// SECRETS_DIRECTORY.
//
//   ./write_secret "ltm monitor http" /Common/probe password checkout-probe

#include "checked_write.h"
#include "../transport/curl_exchange.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// Reads a secret that another program, for example Vault Agent, writes to a file. The context is the
// path of the directory.
static bool directory_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    // Accept only a file name, so a location cannot leave the directory.
    const char *name = lookup->location;
    if (!name || !*name || strchr(name, '/') || strcmp(name, ".") == 0 || strcmp(name, "..") == 0) return false;
    char path[4096];
    int size = snprintf(path, sizeof path, "%s/%s", (const char *)context, name);
    if (size < 0 || (size_t)size >= sizeof path) return false;
    FILE *file = fopen(path, "rb");
    if (!file) return errno == ENOENT; // without a value, this directory does not have the secret
    setvbuf(file, NULL, _IONBF, 0); // stdio then keeps no copy of the secret
    unsigned char secret[4096];
    size_t length = fread(secret, 1, sizeof secret, file);
    bool complete = !ferror(file) && length < sizeof secret;
    fclose(file);
    // Leave out the line end that many tools add.
    if (complete && length != 0 && secret[length - 1] == '\n') --length;
    bool stored = complete && bigip_secret_answer_set(answer, secret, length);
    volatile unsigned char *copy = secret;
    for (size_t i = 0; i < sizeof secret; ++i) copy[i] = 0;
    return stored;
}

static const bigip_secret_resolver *directory_secret_resolver(const char *directory, char **error) {
    size_t size = strlen(directory) + 1;
    char *copy = malloc(size);
    if (!copy) return NULL;
    memcpy(copy, directory, size);
    const bigip_secret_resolver *resolver = bigip_secret_resolver_new(directory_secret, copy, free, error);
    if (!resolver) free(copy);
    return resolver;
}

// Looks in the environment first, and then in the directory.
// The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with that name.
static const bigip_secret_resolver *shop_secrets(const char *directory, char **error) {
    const bigip_secret_resolver *resolvers[2] = {bigip_secret_resolver_env("SHOP_", error), NULL};
    if (resolvers[0]) resolvers[1] = directory_secret_resolver(directory, error);
    const bigip_secret_resolver *chain = resolvers[1] ? bigip_secret_resolver_chain(resolvers, 2, error) : NULL;
    for (size_t i = 0; i < 2; ++i) bigip_secret_resolver_free(resolvers[i]); // the chain shares them
    return chain;
}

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

int main(int argc, char **argv) {
    if (argc != 5) {
        fputs("usage: write_secret COMPONENT OBJECT FIELD SECRET\n", stderr);
        return EXIT_FAILURE;
    }
    const char *port_text = getenv("BIGIP_REST_PORT");
    char *end = NULL;
    long port = port_text ? strtol(port_text, &end, 10) : 443;
    if (port < 1 || port > UINT16_MAX || (port_text && *end)) return fail("BIGIP_REST_PORT", NULL);
    const char *host = required_env("BIGIP_HOST");
    const char *account = required_env("BIGIP_USERNAME");
    const char *journal = required_env("BIGIP_JOURNAL");
    char authority[1024], kind[256];
    int length = snprintf(authority, sizeof authority, "%s%s%s:%ld",
                          strchr(host, ':') && host[0] != '[' ? "[" : "", host,
                          strchr(host, ':') && host[0] != '[' ? "]" : "", port);
    if (length < 1 || (size_t)length >= sizeof authority) return fail("invalid authority", NULL);
    size_t kind_size = strlen(argv[1]);
    if (kind_size == 0 || kind_size >= sizeof kind) return fail("invalid component", NULL);
    for (size_t i = 0; i <= kind_size; ++i) kind[i] = argv[1][i] == ' ' ? '/' : argv[1][i];

    // The driver uses libcurl. It verifies the certificate of the device.
    device endpoint = {
        .host = host, .port = port, .username = account, .password = required_env("BIGIP_PASSWORD"),
        .ca_file = getenv("BIGIP_CA_FILE"),
    };
    const char *directory = required_env("SECRETS_DIRECTORY");
    if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) return fail("libcurl", NULL);

    // Make the source of the secrets, and the connection.
    char *error = NULL;
    const bigip_secret_resolver *secrets = shop_secrets(directory, &error);
    const bigip_exchange *driver = secrets ? bigip_exchange_new(curl_driver, &endpoint, NULL, &error) : NULL;
    if (!driver) {
        bigip_secret_resolver_free(secrets);
        curl_global_cleanup();
        return fail("connection", error);
    }

    bigip_exchange_set_verifies_tls(driver, true);
    // Change the field in a transaction, and read it again.
    // The device must give an encrypted value. If it does not, the program shows an error.
    bigip_connection *connection = NULL;
    bigip_connection *authenticated = NULL;
    bigip_error *problem = NULL;
    int status = EXIT_FAILURE;
    if (bigip_connection_exchange(driver, &connection, &problem) == BIGIP_SUCCEEDED &&
        bigip_connection_with_account(connection, account, &authenticated, &problem) == BIGIP_SUCCEEDED) {
        status = checked_write(authenticated, secrets, authority, journal, kind, argv[1], argv[2], argv[3], argv[4]);
    } else {
        fprintf(stderr, "connection: %s\n", bigip_error_message(problem));
    }
    bigip_error_free(problem);
    bigip_connection_free(authenticated);
    bigip_connection_free(connection);
    bigip_exchange_free(driver);
    bigip_secret_resolver_free(secrets);
    curl_global_cleanup();
    return status;
}
