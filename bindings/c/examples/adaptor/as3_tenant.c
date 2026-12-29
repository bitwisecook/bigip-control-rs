// SPDX-License-Identifier: MIT

// Show what AS3 changes for one tenant, and deploy the tenant.
//
// The program needs a BIG-IP with AS3, and the account of an administrator. Without --apply, it changes
// no object of the tenant. With --apply, it changes the device. Set BIGIP_HOST, BIGIP_USERNAME and
// BIGIP_PASSWORD.
//
//   ./as3_tenant declaration.json Shop [--apply]

#include "../connect.h"

int main(int argc, char **argv) {
    if (argc != 3 && argc != 4) stop("usage: as3_tenant DECLARATION TENANT [--apply]");
    const bool apply = argc == 4 && strcmp(argv[3], "--apply") == 0;
    bigip_error *error = NULL;

    // Read the declaration from the file. A secret must be a token, for example
    // {"secret": "probe", "version": "1"}.
    char *declaration = read_text(argv[1]);

    // Make a transaction for one tenant. AS3 owns the full partition of the tenant. The owner is the name
    // of your application. No other owner can change the partition after this.
    bigip_device *device = open_device(open_rest());
    bigip_transaction *change = NULL;
    check(bigip_device_as3_workload(device, declaration, argv[2], "example-shop", NULL, &change, &error), &error);
    free(declaration);

    // Compare the declaration with the device. AS3 changes no object of the tenant. AS3 keeps a record of
    // the comparison, so the account must have permission to change the device.
    check(bigip_transaction_compare(change, NULL, &error), &error);

    // Show each object that AS3 makes, changes or deletes. AS3 deletes an object that is in the partition and
    // not in the declaration.
    bigip_tenant_reviews *reviews = NULL;
    check(bigip_transaction_tenant_reviews(change, &reviews, &error), &error);
    for (size_t i = 0; i < bigip_tenant_reviews_count(reviews); ++i) {
        const bigip_tenant_review *review = bigip_tenant_reviews_at(reviews, i);
        printf("AS3 %s\n", review->version);
        for (size_t j = 0; j < review->change_count; ++j) {
            const bigip_tenant_change *item = &review->changes[j];
            // AS3 encrypts each secret again, so no comparison shows if a secret is another one.
            const char *effect = item->only_secrets ? "can't compare the secret of" : item->effect;
            printf("%s %s %s\n", effect, item->kind, item->path);
        }
    }
    bigip_tenant_reviews_free(reviews);

    // Show the reasons that stop the change, and the steps without an undo. A device that the laboratory
    // did not test gives the code bigip.qualify.capability.
    bigip_preview *preview = NULL;
    check(bigip_transaction_preview(change, &preview, &error), &error);
    for (size_t i = 0; i < bigip_preview_blocker_count(preview); ++i) {
        const bigip_error *problem = bigip_preview_blocker_at(preview, i);
        printf("stopped: %s: %s\n", bigip_error_code(problem), bigip_error_message(problem));
    }
    for (size_t i = 0; i < bigip_preview_irreversible_count(preview); ++i) {
        printf("no undo: %s\n", bigip_error_message(bigip_preview_irreversible_at(preview, i)));
    }
    bigip_preview_free(preview);

    // Deploy the tenant. The library compares the stored declaration again before the request. A change of a
    // different program after the preview gives an error, and the device stays the same.
    if (apply) {
        bigip_outcome *outcome = NULL;
        check(bigip_transaction_commit(change, NULL, &outcome, &error), &error);
        printf("committed: %s\n", bigip_outcome_committed(outcome) ? "yes" : "no");
        bigip_outcome_free(outcome);
    }
    bigip_transaction_free(change);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}
