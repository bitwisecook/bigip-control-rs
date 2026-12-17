// SPDX-License-Identifier: MIT

// Writes a secret to one field of an object, and makes sure that the device encrypted it.

#include "c/bigip.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// Reads a secret that another program, such as Vault Agent, writes to a file. The context is the
// path of the directory.
static bool directory_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    char path[4096];
    int size = snprintf(path, sizeof path, "%s/%s", (const char *)context, lookup->location);
    if (size < 0 || (size_t)size >= sizeof path) return false;
    FILE *file = fopen(path, "rb");
    if (!file) return errno == ENOENT; // without a value, this directory does not have the secret
    setvbuf(file, NULL, _IONBF, 0); // stdio then keeps no copy of the secret
    unsigned char secret[4096];
    size_t length = fread(secret, 1, sizeof secret, file);
    bool complete = !ferror(file) && length < sizeof secret;
    fclose(file);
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
    const char *insecure = getenv("BIGIP_REST_TEST_INSECURE");
    const bigip_rest_options options = {
        .host = host, .username = required_env("BIGIP_USERNAME"), .password = required_env("BIGIP_PASSWORD"),
        .port = (uint16_t)port,
        .insecure = strcmp(host, "127.0.0.1") == 0 && insecure && strcmp(insecure, "1") == 0,
    };

    char *error = NULL;
    const bigip_secret_resolver *secrets = shop_secrets(required_env("SECRETS_DIRECTORY"), &error);
    if (!secrets) return fail("secrets", error);
    const bigip_writer *writer = bigip_writer_open_rest(&options, secrets, &error);
    bigip_secret_resolver_free(secrets); // the writer shares it
    if (!writer) return fail("connection", error);

    const bigip_secret_field field = {.component = argv[1], .object = argv[2], .field = argv[3]};
    const bigip_secret_token token = {.secret = argv[4]};
    bigip_secret_reason reason;
    bigip_secret_state state = bigip_write_secret(writer, &field, &token, &reason, &error);
    bigip_writer_free(writer);
    if (!state) return fail(bigip_secret_reason_name(reason), error);
    printf("%s of %s %s: %s\n", field.field, field.component, field.object,
           state == BIGIP_SECRET_STATE_ENCRYPTED ? "encrypted" : "not_shown");
    return EXIT_SUCCESS;
}
