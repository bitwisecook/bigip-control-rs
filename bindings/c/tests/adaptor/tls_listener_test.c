// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#undef NDEBUG
#include <assert.h>
#include <stdio.h>
#include <string.h>

static bool credentials(void *context, const char *authority, const char *account, bigip_secret_answer *answer) {
    (void)context;
    assert(authority && strcmp(account, "reader") == 0);
    return bigip_secret_answer_set(answer, "fixture", sizeof("fixture") - 1);
}

static void check(bigip_result result, bigip_error **error) {
    if (*error) fprintf(stderr, "%s: %s\n", bigip_error_code(*error), bigip_error_message(*error));
    assert(result == BIGIP_SUCCEEDED && !*error);
}

static void refused(bigip_result status, bigip_tls_listener_sample *const *sample, bigip_error **error,
                    const char *code) {
    if (*error && strcmp(bigip_error_code(*error), code) != 0) {
        fprintf(stderr, "expected %s, got %s\n", code, bigip_error_code(*error));
    }
    assert(status == BIGIP_FAILED && !*sample && *error && strcmp(bigip_error_code(*error), code) == 0);
    bigip_error_free(*error);
    *error = NULL;
}

static void digest(const char *hex, uint8_t bytes[32]) {
    assert(strlen(hex) == 64);
    for (size_t i = 0; i < 32; ++i) {
        unsigned value = 0;
        assert(sscanf(hex + 2 * i, "%2x", &value) == 1);
        bytes[i] = (uint8_t)value;
    }
}

int main(int argc, char **argv) {
    assert(argc == 7);
    bigip_error *error = NULL;
    bigip_connection *https = NULL, *tmsh = NULL, *plain_https = NULL, *plain = NULL;
    bigip_providers *providers = bigip_providers_in_memory();
    assert(providers && bigip_providers_set_credentials(providers, credentials, NULL, NULL));
    const bigip_tls_options trust = {.ca_file = argv[6]};
    const bigip_tls_options unprotected = {.insecure_skip_verify = true};
    check(bigip_connection_https(argv[5], "reader", &trust, &https, &error), &error);
    check(bigip_connection_shell_over_rest(https, &tmsh, &error), &error);
    check(bigip_connection_https(argv[5], "reader", &unprotected, &plain_https, &error), &error);
    check(bigip_connection_shell_over_rest(plain_https, &plain, &error), &error);

    uint8_t roots[32], leaf[32], wrong[32] = {0};
    digest(argv[3], roots);
    digest(argv[4], leaf);
    bigip_tls_listener_probe probe = {
        .endpoint = argv[1], .verification_name = "localhost", .sni = BIGIP_TLS_SNI_SEND,
        .route_domain = 7, .ca_pem = {(const uint8_t *)argv[2], strlen(argv[2])},
        .leaf_sha256 = {leaf, sizeof(leaf)}, .timeout_ms = 3000,
    };
    const bigip_tcp_identity enrolled = {"baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3"};
    const char *const members[] = {"/Common/local", "/Common/peer"};
    const bigip_tcp_owner_scope group = {"/Common/floating", "/Common/local", members, 2};
    const bigip_tcp_scope local = {BIGIP_TCP_SCOPE_LOCAL_LISTENER, NULL, "/Common/listener", "/Common/addr"};
    const bigip_tcp_scope floating = {BIGIP_TCP_SCOPE_FLOATING_LISTENER, &group, "/Common/listener", "/Common/addr"};

    bigip_tls_listener_sample *samples[2] = {0};
    check(bigip_connection_observe_tls_listener(tmsh, providers, &enrolled, &local, &probe, NULL, &samples[0], &error), &error);
    probe.sni = BIGIP_TLS_SNI_OMIT;
    check(bigip_connection_observe_tls_listener(tmsh, providers, &enrolled, &floating, &probe, NULL, &samples[1], &error), &error);
    probe.sni = BIGIP_TLS_SNI_SEND;
    bigip_tls_listener_sample *failure = NULL;
    refused(bigip_connection_observe_tls_listener(tmsh, providers, &enrolled, &local, &probe, NULL, &failure, &error),
            &failure, &error, "bigip.connection.evidence");
    probe.leaf_sha256 = (bigip_bytes){wrong, sizeof(wrong)};
    refused(bigip_connection_observe_tls_listener(tmsh, providers, &enrolled, &local, &probe, NULL, &failure, &error),
            &failure, &error, "bigip.tls.probe-evidence");
    probe.leaf_sha256 = (bigip_bytes){leaf, sizeof(leaf)};
    refused(bigip_connection_observe_tls_listener(plain, providers, &enrolled, &local, &probe, NULL, &failure, &error),
            &failure, &error, "bigip.connection.carrier");
    bigip_call *call = bigip_call_new(5000);
    assert(call);
    bigip_call_cancel(call);
    refused(bigip_connection_observe_tls_listener(tmsh, providers, &enrolled, &local, &probe, call, &failure, &error),
            &failure, &error, "bigip.wait.cancelled");
    bigip_call_free(call);

    bigip_connection_free(plain);
    bigip_connection_free(plain_https);
    bigip_connection_free(tmsh);
    bigip_connection_free(https);
    bigip_providers_free(providers);
    bigip_logout_all();
    for (size_t i = 0; i < 2; ++i) {
        bigip_tls_listener_summary summary = {0};
        bigip_tcp_sample_summary tcp = {0};
        bigip_tcp_connection_row row = {0};
        assert(bigip_tls_listener_sample_get_summary(samples[i], &summary));
        assert(bigip_tcp_sample_get_summary(summary.tcp, &tcp));
        assert(bigip_tcp_sample_get_row(summary.tcp, &row));
        assert(tcp.match == BIGIP_TCP_MATCH_UNIQUE && tcp.count == 1);
        assert(strcmp(tcp.device.member, enrolled.member) == 0 && strcmp(tcp.device.version, enrolled.version) == 0);
        assert(strcmp(tcp.device.build, enrolled.build) == 0);
        assert(summary.tls.handshake.sni == (i == 0 ? BIGIP_TLS_SNI_SEND : BIGIP_TLS_SNI_OMIT));
        assert(strcmp(summary.tls.handshake.endpoint, argv[1]) == 0);
        assert(strcmp(summary.tls.handshake.verified_name, "localhost") == 0);
        assert(summary.tls.handshake.leaf_der.length > 0 && summary.tls.handshake.trust_roots_sha256.length == 32);
        assert(memcmp(summary.tls.handshake.trust_roots_sha256.data, roots, sizeof(roots)) == 0);
        assert(tcp.query.client.port == summary.tls.local.port && tcp.query.listener.port == summary.tls.peer.port);
        assert(strcmp(tcp.query.client.address, summary.tls.local.ip) == 0);
        assert(strcmp(tcp.query.listener.address, summary.tls.peer.ip) == 0);
        assert(tcp.query.client.has_route_domain && tcp.query.client.route_domain == 7);
        assert(tcp.query.listener.has_route_domain && tcp.query.listener.route_domain == 7);
        assert(row.origin.address && strcmp(row.origin.address, "198.51.100.20") == 0 && row.origin.port == 8443);
        assert(!row.translated_source.address);
        bigip_tls_listener_sample_free(samples[i]);
    }
    bigip_tls_listener_sample_free(NULL);
    puts("TLS listener attribution verified");
}
