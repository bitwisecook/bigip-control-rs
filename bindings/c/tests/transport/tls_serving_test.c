// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#undef NDEBUG
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <time.h>

static const char digest[] = "1111111111111111111111111111111111111111111111111111111111111111";
static const char other[] = "2222222222222222222222222222222222222222222222222222222222222222";

struct fixture {
    uint64_t token;
    unsigned calls;
    bool unknown;
    bool refuse;
    uint32_t sni;
};

static void check(bigip_result result, bigip_error **error) {
    if (*error) fprintf(stderr, "%s: %s\n", bigip_error_code(*error), bigip_error_message(*error));
    assert(result == BIGIP_SUCCEEDED && !*error);
}

static void rejected(bigip_result result, bigip_error **error, const char *code) {
    assert(result == BIGIP_FAILED && *error);
    assert(strcmp(bigip_error_code(*error), code) == 0);
    bigip_error_free(*error);
    *error = NULL;
}

static bool inspect(void *context, uint64_t token, const bigip_tls_inspection_summary *summary) {
    struct fixture *f = context;
    f->token = token;
    f->calls++;
    assert(summary->peer.port && summary->local.port != summary->peer.port);
    assert(summary->handshake.sni == f->sni && summary->handshake.leaf_der.length);
    bigip_error *error = NULL;
    uint64_t remaining = 0;
    check(bigip_tls_inspection_remaining_ms(token, &remaining, &error), &error);
    assert(remaining > 0 && remaining <= 3000);
    if (!f->unknown && !f->refuse) {
        char member[] = "lab2";
        rejected(bigip_tls_serving_set_attribution(token, member, "bad", &error),
                 &error, "bigip.c.argument");
        check(bigip_tls_serving_set_attribution(token, member, digest, &error), &error);
        member[0] = 'x';
        rejected(bigip_tls_serving_set_attribution(token, "other", other, &error),
                 &error, "bigip.c.argument");
    }
    return !f->refuse;
}

static uint32_t verify(const bigip_tls_rollout_request *request, const bigip_tls_handshake_proof *proof) {
    const bigip_tls_configured_selection configured = {
        .path = proof->path, .observed_at = proof->observed_at, .selector_digest = digest,
        .leaf = &request->expected_leaf,
    };
    const bigip_tls_configured_inventory inventory = {request->scope_revision, true, &configured, 1};
    bigip_tls_rollout_report *report = NULL;
    bigip_error *error = NULL;
    check(bigip_tls_verify_rollout(request, &inventory, proof, 1, proof->observed_at,
                                   &report, &error), &error);
    bigip_tls_selection_verification outcome = {0};
    assert(bigip_tls_rollout_selection_at(report, 0, &outcome));
    bigip_tls_rollout_free(report);
    return outcome.status;
}

int main(int argc, char **argv) {
    assert(argc == 4);
    const bigip_bytes ca = {(const uint8_t *)argv[2], strlen(argv[2])};
    const bigip_bytes untrusted = {(const uint8_t *)argv[3], strlen(argv[3])};
    bigip_error *error = NULL;
    char *trust = NULL;
    check(bigip_tls_serving_trust_revision(ca, &trust, &error), &error);
    assert(strlen(trust) == 64);
    bigip_tls_required_selection required = {
        .path = {"lab2", "/Common/shop", BIGIP_TLS_SELECTOR_IRULE, "/Common/choose", "localhost"},
        .selector_digest = digest, .verification_name = "localhost", .trust_revision = trust,
    };
    const uint64_t start = (uint64_t)time(NULL);
    bigip_tls_rollout_request request = {
        .generation = "order-1", .scope_revision = digest, .expected_leaf = {"2", other},
        .evidence_not_before = start, .leaf_expires_at = start + 60,
        .max_evidence_age = 60, .required = &required, .required_count = 1,
    };
    struct fixture f = {.sni = BIGIP_TLS_SNI_SEND};
    bigip_tls_serving_receipt *receipt = NULL;
    bigip_tls_handshake_proof proof = {0};
    bigip_tls_rollout_leaf leaf = {0};
    check(bigip_tls_observe_serving(&request, &required.path, argv[1], ca, 3000,
                                   inspect, &f, &receipt, &error), &error);
    assert(bigip_tls_serving_receipt_get(receipt, &proof, &leaf));
    assert(proof.leaf == &leaf && strcmp(leaf.serial, "2") == 0);
    assert(strcmp(proof.serving_member, "lab2") == 0 && strcmp(proof.selector_digest, digest) == 0);
    assert(proof.chain_verified && proof.fresh_handshake && strcmp(proof.verified_name, "localhost") == 0);
    assert(strcmp(proof.trust_revision, trust) == 0);
    assert(strcmp(proof.generation, "order-1") == 0 && strcmp(proof.scope_revision, digest) == 0);
    assert(verify(&request, &proof) == BIGIP_TLS_SELECTION_WRONG_SERVED_LEAF);
    request.expected_leaf = leaf;
    assert(verify(&request, &proof) == BIGIP_TLS_SELECTION_VERIFIED);
    printf("%s\n%s\n", trust, leaf.sha256);
    /* Keep the first receipt alive while the request borrows its fingerprint. */
    bigip_tls_serving_receipt *named = receipt;
    receipt = NULL;
    rejected(bigip_tls_serving_set_attribution(f.token, "lab2", digest, &error),
             &error, "bigip.c.argument");

    const bigip_tls_serving_path named_path = required.path;
    required.path = (bigip_tls_serving_path){"lab2", "/Common/shop", BIGIP_TLS_SELECTOR_DEFAULT_PROFILE, NULL, NULL};
    f.sni = BIGIP_TLS_SNI_OMIT;
    check(bigip_tls_observe_serving(&request, &required.path, argv[1], ca, 3000,
                                   inspect, &f, &receipt, &error), &error);
    assert(bigip_tls_serving_receipt_get(receipt, &proof, &leaf));
    assert(proof.path.selector == BIGIP_TLS_SELECTOR_DEFAULT_PROFILE && !proof.path.server_name);
    assert(verify(&request, &proof) == BIGIP_TLS_SELECTION_VERIFIED);
    bigip_tls_serving_receipt_free(receipt);
    receipt = NULL;

    f.unknown = true;
    f.sni = BIGIP_TLS_SNI_SEND;
    required.path = named_path;
    check(bigip_tls_observe_serving(&request, &required.path, argv[1], ca, 3000,
                                   inspect, &f, &receipt, &error), &error);
    assert(bigip_tls_serving_receipt_get(receipt, &proof, &leaf));
    assert(!proof.serving_member && !proof.selector_digest);
    assert(verify(&request, &proof) == BIGIP_TLS_SELECTION_UNVERIFIED_MEMBER);
    bigip_tls_serving_receipt_free(receipt);
    receipt = NULL;

    f.refuse = true;
    f.sni = BIGIP_TLS_SNI_OMIT;
    required.path = (bigip_tls_serving_path){"lab2", "/Common/shop", BIGIP_TLS_SELECTOR_DEFAULT_PROFILE, NULL, NULL};
    rejected(bigip_tls_observe_serving(&request, &required.path, argv[1], ca, 3000,
                                      inspect, &f, &receipt, &error), &error, "bigip.tls.inspection-refused");
    assert(!receipt);
    rejected(bigip_tls_observe_serving(&request, &required.path, argv[1], untrusted, 3000,
                                      inspect, &f, &receipt, &error), &error, "bigip.transport.certificate");
    assert(!receipt);
    rejected(bigip_tls_observe_serving(&request, &named_path, argv[1], ca, 3000,
                                      inspect, &f, &receipt, &error), &error, "bigip.c.argument");
    assert(!receipt && f.calls == 4);
    bigip_tls_serving_receipt_free(named);
    bigip_text_free(trust);
    return 0;
}
