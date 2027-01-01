// SPDX-License-Identifier: MIT

#ifndef BIGIP_EXAMPLE_CHECKED_WRITE_H
#define BIGIP_EXAMPLE_CHECKED_WRITE_H

#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// Writes one secret field of an object in a checked transaction. The journal records a reference
// to the secret, and not its value.
static int checked_write(const bigip_connection *connection, const bigip_secret_resolver *resolver,
                         const char *authority, const char *journal, const char *kind,
                         const char *component, const char *object, const char *field,
                         const char *secret) {
    bigip_error *error = NULL;
    bigip_driver *driver = NULL;
    bigip_drivers *drivers = bigip_drivers_new();
    bigip_providers *providers = NULL;
    bigip_adaptor *adaptor = NULL;
    bigip_device *device = NULL;
    bigip_key *key = NULL;
    bigip_transaction *tx = NULL;
    bigip_outcome *outcome = NULL;
    const char *path[] = {field};
    const bigip_secret_token token = {.secret = secret};
    int status = EXIT_FAILURE;
    // Open the device, and keep a journal on the disk. Each call gives its handle to the next one,
    // and the first error stops the chain.
    if (drivers &&
        bigip_driver_rest(connection, &driver, &error) == BIGIP_SUCCEEDED &&
        bigip_drivers_add(drivers, authority, driver, &error) == BIGIP_SUCCEEDED &&
        bigip_providers_journal(journal, &providers, &error) == BIGIP_SUCCEEDED &&
        bigip_providers_set_secrets(providers, resolver) &&
        bigip_adaptor_open(drivers, providers, NULL, &adaptor, &error) == BIGIP_SUCCEEDED &&
        bigip_adaptor_device(adaptor, authority, &device, &error) == BIGIP_SUCCEEDED &&
        bigip_device_key(device, kind, object, &key, &error) == BIGIP_SUCCEEDED &&
        bigip_device_transaction(device, NULL, &tx, &error) == BIGIP_SUCCEEDED &&
        bigip_transaction_secret(tx, key, path, 1, &token, &error) == BIGIP_SUCCEEDED &&
        // The previous secret is unavailable, so an inverse cannot restore it.
        bigip_transaction_accept_irreversible(tx, &error) == BIGIP_SUCCEEDED &&
        bigip_transaction_commit(tx, NULL, &outcome, &error) == BIGIP_SUCCEEDED) {
        // Tell if the device got a new value.
        printf("%s of %s %s: %s\n", field, component, object,
               bigip_outcome_committed(outcome) ? "committed" : "unchanged");
        status = EXIT_SUCCESS;
    } else if (error) {
        fprintf(stderr, "%s: %s\n", bigip_error_code(error), bigip_error_message(error));
    } else {
        fputs("The checked transaction could not be opened\n", stderr);
    }

    // Release the handles in the reverse order. A null pointer is permitted here.
    bigip_outcome_free(outcome);
    bigip_transaction_free(tx);
    bigip_key_free(key);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    bigip_providers_free(providers);
    bigip_drivers_free(drivers);
    bigip_driver_free(driver);
    bigip_error_free(error);
    return status;
}

#endif
