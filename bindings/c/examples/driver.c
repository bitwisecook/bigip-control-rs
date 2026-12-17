// SPDX-License-Identifier: MIT

// Reads a pool and writes a secret through a driver that uses libcurl.

#include "c/bigip.h"

#include <curl/curl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// The options of one device. Each request has its own connection.
typedef struct {
    const char *host;
    const char *username;
    const char *password;
    long port;
    bool verify_tls;
} device;

static size_t add_body(char *data, size_t size, size_t count, void *answer) {
    return bigip_rest_answer_add_body(answer, data, size * count) ? size * count : 0;
}

static bool send_request(CURL *curl, const device *device, const bigip_rest_message *request,
                         struct curl_slist **headers, bigip_rest_answer *answer) {
    char url[8192], header[8192];
    int size = snprintf(url, sizeof url, "https://%s:%ld%s", device->host, device->port, request->target);
    if (size < 0 || (size_t)size >= sizeof url) return false;
    for (size_t i = 0; i < request->header_count; ++i) {
        const bigip_rest_header *item = &request->headers[i];
        size = snprintf(header, sizeof header, "%.*s: %.*s", (int)item->name.length, (const char *)item->name.data,
                        (int)item->value.length, (const char *)item->value.data);
        if (size < 0 || (size_t)size >= sizeof header) return false;
        struct curl_slist *longer = curl_slist_append(*headers, header);
        if (!longer) return false;
        *headers = longer;
    }
    curl_easy_setopt(curl, CURLOPT_URL, url);
    curl_easy_setopt(curl, CURLOPT_CUSTOMREQUEST, request->method);
    curl_easy_setopt(curl, CURLOPT_HTTPHEADER, *headers);
    curl_easy_setopt(curl, CURLOPT_USERAGENT, "shop-release/1");
    curl_easy_setopt(curl, CURLOPT_USERNAME, device->username);
    curl_easy_setopt(curl, CURLOPT_PASSWORD, device->password);
    curl_easy_setopt(curl, CURLOPT_TIMEOUT, 30L);
    curl_easy_setopt(curl, CURLOPT_SSL_VERIFYPEER, device->verify_tls ? 1L : 0L);
    curl_easy_setopt(curl, CURLOPT_SSL_VERIFYHOST, device->verify_tls ? 2L : 0L);
    curl_easy_setopt(curl, CURLOPT_WRITEFUNCTION, add_body);
    curl_easy_setopt(curl, CURLOPT_WRITEDATA, answer);
    if (request->body.length) {
        // libcurl reads the body from this memory, and makes no copy of it.
        curl_easy_setopt(curl, CURLOPT_POSTFIELDSIZE_LARGE, (curl_off_t)request->body.length);
        curl_easy_setopt(curl, CURLOPT_POSTFIELDS, request->body.data);
    }
    if (curl_easy_perform(curl) != CURLE_OK) return false;

    long status = 0;
    curl_easy_getinfo(curl, CURLINFO_RESPONSE_CODE, &status);
    struct curl_header *item = NULL;
    while ((item = curl_easy_nextheader(curl, CURLH_HEADER, -1, item)) != NULL) {
        if (!bigip_rest_answer_add_header(answer, item->name, item->value)) return false;
    }
    return bigip_rest_answer_set_status(answer, (uint16_t)status);
}

static bool curl_driver(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    CURL *curl = curl_easy_init();
    struct curl_slist *headers = NULL;
    bool sent = curl && send_request(curl, context, request, &headers, answer);
    curl_slist_free_all(headers);
    curl_easy_cleanup(curl);
    return sent;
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

static bool print_members(const bigip_rest_driver *driver, const char *pool, char **error) {
    const bigip_session *session = bigip_session_open_driver(driver, error);
    if (!session) return false;
    const bigip_pool_members *members = bigip_session_pool_members(session, pool, error);
    bigip_session_free(session);
    bool present = bigip_pool_members_state(members) == BIGIP_READ_PRESENT;
    if (present) printf("%s has %zu members\n", pool, bigip_pool_members_count(members));
    bigip_pool_members_free(members);
    return present;
}

int main(int argc, char **argv) {
    if (argc != 4) {
        fputs("usage: driver POOL HTTP_MONITOR SECRET\n", stderr);
        return EXIT_FAILURE;
    }
    const char *port = getenv("BIGIP_REST_PORT");
    const char *insecure = getenv("BIGIP_REST_TEST_INSECURE");
    device device = {
        .host = required_env("BIGIP_HOST"), .username = required_env("BIGIP_USERNAME"),
        .password = required_env("BIGIP_PASSWORD"), .port = port ? strtol(port, NULL, 10) : 443,
    };
    device.verify_tls = strcmp(device.host, "127.0.0.1") != 0 || !insecure || strcmp(insecure, "1") != 0;
    curl_global_init(CURL_GLOBAL_DEFAULT);

    char *error = NULL;
    const bigip_rest_driver *driver = bigip_rest_driver_new(curl_driver, &device, NULL, &error);
    if (!driver) return fail("driver", error);
    if (!print_members(driver, argv[1], &error)) {
        bigip_rest_driver_free(driver);
        return fail("pool", error);
    }
    // The secret checkout-probe is in SHOP_CHECKOUT_PROBE.
    // curl_driver verifies the certificate. Only a test fixture on this host turns it off.
    bigip_rest_driver_set_verifies_tls(driver, true);
    const bigip_secret_resolver *secrets = bigip_secret_resolver_env("SHOP_", &error);
    const bigip_writer *writer = secrets ? bigip_writer_open_driver(driver, secrets, &error) : NULL;
    bigip_secret_resolver_free(secrets);
    bigip_rest_driver_free(driver); // the writer shares it
    if (!writer) return fail("connection", error);

    const bigip_secret_field field = {.component = "ltm monitor http", .object = argv[2], .field = "password"};
    const bigip_secret_token token = {.secret = argv[3]};
    bigip_secret_reason reason;
    bigip_secret_state state = bigip_write_secret(writer, &field, &token, &reason, &error);
    bigip_writer_free(writer);
    if (!state) return fail(bigip_secret_reason_name(reason), error);
    printf("%s of %s %s: %s\n", field.field, field.component, field.object,
           state == BIGIP_SECRET_STATE_ENCRYPTED ? "encrypted" : "not_shown");
    return EXIT_SUCCESS;
}
