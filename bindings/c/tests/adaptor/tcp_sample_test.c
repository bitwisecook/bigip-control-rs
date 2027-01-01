// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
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

static void refused(bigip_result result, bigip_error **error, const char *code) {
    assert(result == BIGIP_FAILED && *error);
    assert(strcmp(bigip_error_code(*error), code) == 0);
    bigip_error_free(*error);
    *error = NULL;
}

static const bigip_tcp_identity enrolled = {"baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3"};
static const bigip_tcp_tuple query = {{"192.0.2.1", 0, 51000, true}, {"192.0.2.2", 0, 443, true}};

static bigip_tcp_sample *read_tcp(const bigip_connection *connection, const bigip_providers *providers,
                                  bigip_tcp_scope scope, uint32_t outcome, size_t count) {
    bigip_error *error = NULL;
    bigip_tcp_sample *sample = NULL;
    bigip_tcp_sample_summary summary = {0};
    check(bigip_connection_read_tcp(connection, providers, &enrolled, &query, &scope, NULL, &sample, &error), &error);
    assert(bigip_tcp_sample_get_summary(sample, &summary));
    assert(summary.match == outcome && summary.count == count);
    assert(strcmp(summary.device.member, enrolled.member) == 0);
    assert(strcmp(summary.device.version, enrolled.version) == 0);
    assert(strcmp(summary.device.build, enrolled.build) == 0);
    assert(summary.query.client.port == query.client.port && summary.query.listener.port == query.listener.port);
    assert(summary.query.client.has_route_domain && summary.query.client.route_domain == 0);
    assert(summary.observed_at.seconds > 0 && summary.observed_at.nanoseconds < 1000000000U);
    return sample;
}

int main(int argc, char **argv) {
    assert(argc == 3);
    bigip_error *error = NULL;
    bigip_connection *https = NULL;
    bigip_connection *tmsh = NULL;
    bigip_providers *providers = bigip_providers_in_memory();
    assert(providers && bigip_providers_set_credentials(providers, credentials, NULL, NULL));
    const bigip_tls_options trust = {.ca_file = argv[2]};
    check(bigip_connection_https(argv[1], "reader", &trust, &https, &error), &error);
    check(bigip_connection_shell_over_rest(https, &tmsh, &error), &error);

    const bigip_tcp_scope exact = {.kind = BIGIP_TCP_SCOPE_EXACT};
    const char *const peers[] = {"/Common/local", "/Common/peer"};
    const bigip_tcp_owner_scope group = {"/Common/floating", "/Common/local", peers, 2};
    const bigip_tcp_scope owner = {.kind = BIGIP_TCP_SCOPE_OWNER, .owner = &group};
    const bigip_tcp_scope local = {BIGIP_TCP_SCOPE_LOCAL_LISTENER, NULL, "/Common/listener", "/Common/192.0.2.2"};
    const bigip_tcp_scope floating = {BIGIP_TCP_SCOPE_FLOATING_LISTENER, &group, "/Common/listener", "/Common/192.0.2.2"};

    bigip_tcp_connection_row row = {0};
    bigip_tcp_sample *absent = read_tcp(tmsh, providers, exact, BIGIP_TCP_MATCH_ABSENT, 0);
    assert(!bigip_tcp_sample_get_row(absent, &row));
    bigip_tcp_sample_free(absent);
    bigip_tcp_sample *ambiguous = read_tcp(tmsh, providers, owner, BIGIP_TCP_MATCH_AMBIGUOUS, 2);
    assert(!bigip_tcp_sample_get_row(ambiguous, &row));
    bigip_tcp_sample_free(ambiguous);
    bigip_tcp_sample *local_sample = read_tcp(tmsh, providers, local, BIGIP_TCP_MATCH_UNIQUE, 1);
    bigip_tcp_sample *floating_sample = read_tcp(tmsh, providers, floating, BIGIP_TCP_MATCH_UNIQUE, 1);
    assert(bigip_tcp_sample_get_row(floating_sample, &row));
    assert(row.translated_source.address && row.translated_source.port == 62000);
    bigip_tcp_sample_free(floating_sample);

    bigip_tcp_sample *failure = NULL;
    refused(bigip_connection_read_tcp(tmsh, providers, &enrolled, &query, &local, NULL, &failure, &error),
            &error, "bigip.preview.incomplete-baseline");
    assert(!failure);
    const char *const duplicate[] = {"/Common/local", "/Common/local"};
    const bigip_tcp_owner_scope bad_group = {group.group, group.local, duplicate, 2};
    const bigip_tcp_scope bad = {.kind = BIGIP_TCP_SCOPE_OWNER, .owner = &bad_group};
    refused(bigip_connection_read_tcp(tmsh, providers, &enrolled, &query, &bad, NULL, &failure, &error),
            &error, "bigip.c.argument");
    const bigip_tcp_scope incomplete = {.kind = BIGIP_TCP_SCOPE_FLOATING_LISTENER, .owner = &group};
    refused(bigip_connection_read_tcp(tmsh, providers, &enrolled, &query, &incomplete, NULL, &failure, &error),
            &error, "bigip.c.argument");
    bigip_call *call = bigip_call_new(5000);
    bigip_call_cancel(call);
    refused(bigip_connection_read_tcp(tmsh, providers, &enrolled, &query, &exact, call, &failure, &error),
            &error, "bigip.wait.cancelled");
    bigip_call_free(call);
    assert(!failure);

    bigip_connection_free(tmsh);
    bigip_connection_free(https);
    bigip_providers_free(providers);
    bigip_logout_all();
    assert(bigip_tcp_sample_get_row(local_sample, &row));
    assert(strcmp(row.client_side.client.address, "192.0.2.1") == 0);
    assert(!row.translated_source.address);
    assert(row.origin.address && strcmp(row.origin.address, "198.51.100.20") == 0 && row.origin.port == 8443);
    assert(!row.origin.has_route_domain);
    bigip_tcp_sample_free(local_sample);
    bigip_tcp_sample_free(NULL);
    puts("TCP evidence verified");
}
