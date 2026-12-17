// SPDX-License-Identifier: MIT

// Asks one built-in resolver for one secret. test_resolvers.py compares the answers.

#include "../../bigip.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int fail(char *error) {
    fprintf(stderr, "%s\n", error ? error : "usage: resolver_fixture KIND LOCATION [ARGUMENT]...");
    bigip_parse_error_free(error);
    return EXIT_FAILURE;
}

int main(int argc, char **argv) {
    if (argc < 3) return fail(NULL);
    const char *kind = argv[1];
    char *error = NULL;
    const bigip_secret_resolver *resolver = NULL;
    if (strcmp(kind, "env") == 0) {
        resolver = bigip_secret_resolver_env(argv[3], &error);
    } else if (strcmp(kind, "dotenv") == 0 && argc > 3) {
        resolver = bigip_secret_resolver_dotenv(argv[3], argv[4], &error);
    } else if (strcmp(kind, "key_value") == 0) {
        resolver = bigip_secret_resolver_key_value(argv[3], &error);
    } else if (strcmp(kind, "arguments") == 0) {
        // The location takes the place of the name of the program.
        resolver = bigip_secret_resolver_arguments(argc - 2, argv + 2, &error);
    }
    if (!resolver) return fail(error);
    const bigip_secret_lookup lookup = {.location = argv[2]};
    bigip_secret_reason reason;
    const bigip_secret_value *value = bigip_secret_resolver_resolve(resolver, &lookup, &reason, &error);
    bigip_secret_resolver_free(resolver);
    if (!value && reason != BIGIP_SECRET_NOT_FOUND) return fail(error);
    if (value) {
        const bigip_bytes bytes = bigip_secret_value_bytes(value);
        putchar('=');
        if (bytes.length) fwrite(bytes.data, 1, bytes.length, stdout);
    } else {
        fputs("not_found", stdout);
    }
    bigip_parse_error_free(error);
    bigip_secret_value_free(value);
    return EXIT_SUCCESS;
}
