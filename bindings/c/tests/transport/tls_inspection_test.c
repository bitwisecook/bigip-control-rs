// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#define _POSIX_C_SOURCE 200809L
#include "c/bigip.h"

#undef NDEBUG
#include <assert.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

struct fixture {
    const char *endpoint;
    bigip_bytes ca;
    bigip_connection *tmsh;
    bigip_providers *providers;
    uint64_t saved;
    unsigned calls;
};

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

static bool credentials(void *unused, const char *authority, const char *account, bigip_secret_answer *answer) {
    (void)unused;
    assert(authority && strcmp(account, "reader") == 0);
    return bigip_secret_answer_set(answer, "fixture", sizeof("fixture") - 1);
}

static void inactive(uint64_t token) {
    uint64_t limit = 1;
    bigip_error *error = NULL;
    refused(bigip_tls_inspection_remaining_ms(token, &limit, &error), &error, "bigip.c.argument");
    assert(limit == 0);
}

static void *cross_thread(void *context) {
    inactive(*(const uint64_t *)context);
    return NULL;
}

static bool nested(void *context, uint64_t token, const bigip_tls_inspection_summary *summary) {
    const struct fixture *f = context;
    assert(summary->handshake.sni == BIGIP_TLS_SNI_OMIT && token != f->saved);
    inactive(f->saved);
    return true;
}

static bool inspect(void *context, uint64_t token, const bigip_tls_inspection_summary *summary) {
    struct fixture *f = context;
    f->saved = token;
    f->calls++;
    assert(summary->handshake.leaf_der.length && summary->handshake.sni == BIGIP_TLS_SNI_SEND);
    assert(strcmp(summary->local.ip, "127.0.0.1") == 0 && summary->local.port && !summary->local.scope_id);
    assert(strcmp(summary->peer.ip, "127.0.0.1") == 0 && summary->peer.port && !summary->peer.scope_id);
    bigip_error *error = NULL;
    pthread_t thread;
    assert(pthread_create(&thread, NULL, cross_thread, &token) == 0);
    assert(pthread_join(thread, NULL) == 0);
    bigip_tls_handshake *inner = NULL;
    check(bigip_tls_inspect_handshake(f->endpoint, "localhost", BIGIP_TLS_SNI_OMIT, f->ca, 1000,
                                    nested, f, &inner, &error), &error);
    bigip_tls_handshake_free(inner);

    static const char request[] = "HEAD /inspect HTTP/1.1\r\nHost: localhost\r\n\r\n";
    size_t sent = 0;
    while (sent != sizeof(request) - 1) {
        size_t count = 0;
        const bigip_bytes bytes = {(const uint8_t *)request + sent, sizeof(request) - 1 - sent};
        check(bigip_tls_inspection_write(token, bytes, &count, &error), &error);
        assert(count > 0);
        sent += count;
    }
    check(bigip_tls_inspection_flush(token, &error), &error);

    char response[1024] = {0};
    size_t received = 0;
    while (!strstr(response, "\r\n\r\n")) {
        assert(received < sizeof(response) - 1);
        size_t count = 0;
        check(bigip_tls_inspection_read(token, (uint8_t *)response + received, sizeof(response) - 1 - received,
                                       &count, &error), &error);
        assert(count > 0);
        received += count;
    }
    assert(strncmp(response, "HTTP/1.1 204 ", 13) == 0);

    uint64_t limit = 0;
    check(bigip_tls_inspection_remaining_ms(token, &limit, &error), &error);
    assert(limit > 0 && limit <= 5000);
    bigip_call *call = bigip_call_new((uint32_t)limit);
    const bigip_tcp_identity expected = {"baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3"};
    const bigip_tcp_tuple query = {
        {summary->local.ip, 0, summary->local.port, true}, {summary->peer.ip, 0, summary->peer.port, true},
    };
    const bigip_tcp_scope scope = {.kind = BIGIP_TCP_SCOPE_EXACT};
    bigip_tcp_sample *sample = NULL;
    check(bigip_connection_read_tcp(f->tmsh, f->providers, &expected, &query, &scope, call, &sample, &error), &error);
    bigip_tcp_connection_row row = {0};
    assert(bigip_tcp_sample_get_row(sample, &row) && row.origin.port == 8443);
    bigip_tcp_sample_free(sample);
    bigip_call_free(call);
    return true;
}

static bool reject(void *context, uint64_t token, const bigip_tls_inspection_summary *summary) {
    (void)summary;
    struct fixture *f = context;
    f->saved = token;
    f->calls++;
    return false;
}

static bool late(void *context, uint64_t token, const bigip_tls_inspection_summary *summary) {
    (void)reject(context, token, summary);
    struct timespec delay = {.tv_nsec = 650000000};
    assert(nanosleep(&delay, NULL) == 0);
    return true;
}

int main(int argc, char **argv) {
    assert(argc == 6);
    bigip_error *error = NULL;
    struct fixture f = {.endpoint = argv[1], .ca = {(const uint8_t *)argv[2], strlen(argv[2])}};
    const bigip_bytes unknown = {(const uint8_t *)argv[3], strlen(argv[3])};
    const bigip_tls_options trust = {.ca_file = argv[5]};
    bigip_connection *https = NULL;
    check(bigip_connection_https(argv[4], "reader", &trust, &https, &error), &error);
    check(bigip_connection_shell_over_rest(https, &f.tmsh, &error), &error);
    f.providers = bigip_providers_in_memory();
    assert(f.providers && bigip_providers_set_credentials(f.providers, credentials, NULL, NULL));
    bigip_tls_handshake *result = NULL;
    check(bigip_tls_inspect_handshake(f.endpoint, "localhost", BIGIP_TLS_SNI_SEND, f.ca, 5000,
                                    inspect, &f, &result, &error), &error);
    assert(result && f.calls == 1);
    inactive(f.saved);
    bigip_tls_handshake_summary observed = {0};
    assert(bigip_tls_handshake_get_summary(result, &observed) && observed.leaf_der.length > 0);
    bigip_tls_handshake_free(result);
    result = NULL;
    refused(bigip_tls_inspect_handshake(f.endpoint, "wrong.example", BIGIP_TLS_SNI_SEND, f.ca, 3000,
                                       reject, &f, &result, &error), &error, "bigip.transport.certificate");
    refused(bigip_tls_inspect_handshake(f.endpoint, "localhost", BIGIP_TLS_SNI_OMIT, unknown, 3000,
                                       reject, &f, &result, &error), &error, "bigip.transport.certificate");
    assert(!result && f.calls == 1);
    refused(bigip_tls_inspect_handshake(f.endpoint, "localhost", BIGIP_TLS_SNI_OMIT, f.ca, 3000,
                                       reject, &f, &result, &error), &error, "bigip.tls.inspection-refused");
    assert(!result && f.calls == 2);
    inactive(f.saved);
    refused(bigip_tls_inspect_handshake(f.endpoint, "localhost", BIGIP_TLS_SNI_SEND, f.ca, 500,
                                       late, &f, &result, &error), &error, "bigip.tls.inspection-deadline");
    assert(!result && f.calls == 3);
    inactive(f.saved);
    refused(bigip_tls_inspect_handshake(f.endpoint, "localhost", BIGIP_TLS_SNI_SEND, f.ca, 3000,
                                       NULL, &f, &result, &error), &error, "bigip.c.argument");
    bigip_connection_free(f.tmsh);
    bigip_connection_free(https);
    bigip_providers_free(f.providers);
    bigip_logout_all();
    puts("TLS inspection verified");
}
