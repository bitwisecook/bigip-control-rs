/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The registrations of callbacks in the library that refusing_library.py makes. The one that
 * BIGIP_TEST_REFUSE names fails. As the headers say, its context then stays with the caller.
 */

#include "c/bigip.h"
#include "c/bigip/control.h"

#include <stdlib.h>
#include <string.h>

const bigip_exchange *bigip_real_exchange_new(bigip_exchange_function send, void *context,
                                              void (*release)(void *context), char **error);
const bigip_secret_resolver *bigip_real_secret_resolver_new(bigip_secret_resolver_function resolve, void *context,
                                                            void (*release)(void *context), char **error);
bool bigip_real_providers_set_credentials(bigip_providers *providers, bigip_credentials_function function,
                                          void *context, void (*release)(void *context));

static bool refuses(const char *registration) {
    const char *name = getenv("BIGIP_TEST_REFUSE");
    return name != NULL && strcmp(name, registration) == 0;
}

const bigip_exchange *bigip_exchange_new(bigip_exchange_function send, void *context,
                                         void (*release)(void *context), char **error) {
    /* Without a function, the library itself refuses, with its own message. */
    return bigip_real_exchange_new(refuses("exchange") ? NULL : send, context, release, error);
}

const bigip_secret_resolver *bigip_secret_resolver_new(bigip_secret_resolver_function resolve, void *context,
                                                       void (*release)(void *context), char **error) {
    return bigip_real_secret_resolver_new(refuses("resolver") ? NULL : resolve, context, release, error);
}

bool bigip_providers_set_credentials(bigip_providers *providers, bigip_credentials_function function, void *context,
                                     void (*release)(void *context)) {
    return bigip_real_providers_set_credentials(providers, refuses("credentials") ? NULL : function, context,
                                                release);
}
