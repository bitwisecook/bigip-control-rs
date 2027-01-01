// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#undef NDEBUG
#include <assert.h>
#include <stdio.h>
#include <string.h>

#define REVISION "1111111111111111111111111111111111111111111111111111111111111111"
#define SELECTOR "2222222222222222222222222222222222222222222222222222222222222222"
#define TRUST "3333333333333333333333333333333333333333333333333333333333333333"
#define LEAF "4444444444444444444444444444444444444444444444444444444444444444"
#define FALLBACK "5555555555555555555555555555555555555555555555555555555555555555"

int main(void) {
    const uint64_t now = UINT64_C(9007199254740993);
    const bigip_tls_rollout_leaf leaf = {"abc", LEAF};
    const bigip_tls_rollout_leaf fallback = {"abc", FALLBACK};
    char generation[] = "renewal-7";
    char member[] = "west-b";
    const bigip_tls_serving_path named = {
        "east-a", "/Fixture/site", BIGIP_TLS_SELECTOR_SNI, NULL, "site.example"
    };
    const bigip_tls_serving_path default_profile = {
        "east-a", "/Fixture/site", BIGIP_TLS_SELECTOR_DEFAULT_PROFILE, NULL, NULL
    };
    const bigip_tls_serving_path irule = {
        member, "/Fixture/site", BIGIP_TLS_SELECTOR_IRULE, "/Fixture/select-tls", "site.example"
    };
    const bigip_tls_required_selection required[] = {
        {named, SELECTOR, "site.example", TRUST},
        {default_profile, SELECTOR, "site.example", TRUST},
        {irule, SELECTOR, "site.example", TRUST},
    };
    const bigip_tls_configured_selection configured[] = {
        {default_profile, now, SELECTOR, &leaf},
        {irule, now, SELECTOR, &leaf},
        {named, now, SELECTOR, &leaf},
    };
    bigip_tls_rollout_request request = {
        generation, REVISION, leaf, now - 60, now + 60, 10, required, 3
    };
    bigip_tls_configured_inventory inventory = {REVISION, true, configured, 3};
    bigip_tls_handshake_proof proofs[] = {
        {generation, REVISION, irule, member, now, true, &fallback, SELECTOR, true, TRUST, "site.example"},
        {generation, REVISION, named, "east-a", now, true, &leaf, SELECTOR, true, TRUST, "site.example"},
        {generation, REVISION, default_profile, "east-a", now, true, &leaf, SELECTOR, true, TRUST, "site.example"},
    };

    bigip_tls_rollout_report *held = NULL, *verified = NULL;
    bigip_error *error = NULL;
    assert(bigip_tls_verify_rollout(&request, &inventory, proofs, 3, now, &held, &error) == BIGIP_SUCCEEDED);
    assert(error == NULL && held != NULL);
    proofs[0].leaf = &leaf;
    assert(bigip_tls_verify_rollout(&request, &inventory, proofs, 3, now, &verified, &error) == BIGIP_SUCCEEDED);
    assert(error == NULL && verified != NULL);

    bigip_tls_rollout_report *incomplete = NULL;
    inventory.complete = false;
    assert(bigip_tls_verify_rollout(&request, &inventory, proofs, 2, now, &incomplete, &error) == BIGIP_SUCCEEDED);
    assert(bigip_tls_rollout_hold_count(incomplete) == 1);
    assert(bigip_tls_rollout_hold_at(incomplete, 0) == BIGIP_TLS_SCOPE_INCOMPLETE_INVENTORY);
    assert(bigip_tls_rollout_hold_at(incomplete, 1) == 0);
    bigip_tls_selection_verification selection;
    assert(bigip_tls_rollout_selection_at(incomplete, 1, &selection));
    assert(selection.status == BIGIP_TLS_SELECTION_MISSING_HANDSHAKE);
    assert(selection.path.server_name == NULL);
    bigip_tls_rollout_free(incomplete);

    memset(generation, 'x', sizeof(generation) - 1);
    memset(member, 'x', sizeof(member) - 1);
    bigip_tls_rollout_summary summary;
    assert(bigip_tls_rollout_get_summary(held, &summary));
    assert(!summary.complete && summary.evaluated_at == now);
    assert(strcmp(summary.generation, "renewal-7") == 0);
    assert(strcmp(summary.reviewed_scope_revision, REVISION) == 0);
    assert(strcmp(summary.observed_scope_revision, REVISION) == 0);
    assert(bigip_tls_rollout_selection_count(held) == 3);
    assert(bigip_tls_rollout_selection_at(held, 2, &selection));
    assert(selection.status == BIGIP_TLS_SELECTION_WRONG_SERVED_LEAF);
    assert(strcmp(selection.path.member, "west-b") == 0);
    assert(strcmp(selection.path.selector_object, "/Fixture/select-tls") == 0);
    assert(!bigip_tls_rollout_selection_at(held, 3, &selection));
    bigip_tls_rollout_free(held);
    assert(bigip_tls_rollout_get_summary(verified, &summary) && summary.complete);
    assert(bigip_tls_rollout_selection_at(verified, 1, &selection));
    assert(selection.path.selector == BIGIP_TLS_SELECTOR_DEFAULT_PROFILE);
    assert(selection.path.selector_object == NULL && selection.path.server_name == NULL);
    assert(selection.status == BIGIP_TLS_SELECTION_VERIFIED);
    bigip_tls_rollout_free(verified);

    bigip_tls_rollout_report *invalid = NULL;
    inventory.complete = true;
    assert(bigip_tls_verify_rollout(&request, &inventory, NULL, 0, now, &invalid, &error) == BIGIP_SUCCEEDED);
    assert(error == NULL && invalid != NULL);
    assert(bigip_tls_rollout_selection_at(invalid, 0, &selection));
    assert(selection.status == BIGIP_TLS_SELECTION_MISSING_HANDSHAKE);
    bigip_tls_rollout_free(invalid);
    invalid = NULL;
    assert(bigip_tls_verify_rollout(&request, &inventory, NULL, 1, now, &invalid, &error) == BIGIP_FAILED);
    assert(invalid == NULL && error != NULL);
    assert(strcmp(bigip_error_code(error), "bigip.c.argument") == 0);
    bigip_error_free(error);
    error = NULL;
    request.scope_revision = "invalid";
    assert(bigip_tls_verify_rollout(&request, &inventory, NULL, 0, now, &invalid, &error) == BIGIP_FAILED);
    assert(invalid == NULL && error != NULL);
    assert(strcmp(bigip_error_code(error), "bigip.c.argument") == 0);
    bigip_error_free(error);
    puts("C fleet TLS rollout passed");
}
