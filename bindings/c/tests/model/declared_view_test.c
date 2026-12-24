// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include <c/bigip.h>

#include <assert.h>
#include <string.h>

static const char DOCUMENT[] =
    "{\"name\": \"shop\", \"partition\": \"Store\", \"resources\": ["
    "{\"kind\": \"tm:ltm:virtual\", \"properties\": {\"name\": \"https\", \"pool\": \"web\"}},"
    "{\"kind\": \"tm:ltm:unknown\", \"properties\": {\"name\": \"web\"}},"
    "{\"kind\": \"tm:ltm:pool\", \"properties\": {\"name\": \"web\", \"description\": \"api\"}}]}";

static void check_failure(bigip_result result, bigip_error **error, const char *code) {
    assert(result == BIGIP_FAILED && *error != NULL);
    assert(strcmp(bigip_error_code(*error), code) == 0);
    bigip_error_free(*error);
    *error = NULL;
}

int main(void) {
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    assert(bigip_declared_view(NULL, DOCUMENT, &view, &error) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_view_authority(view), "") == 0 && bigip_view_count(view) == 2);

    const bigip_key *server = NULL;
    const bigip_key *pool = NULL;
    assert(bigip_view_declared(view, 0, &server, &error) == BIGIP_SUCCEEDED);
    assert(bigip_view_declared(view, 2, &pool, &error) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_key_name(pool), "/Store/shop/web") == 0);

    bigip_links *links = NULL;
    assert(bigip_view_links(view, server, "default-pool", NULL, NULL, &links, &error) ==
           BIGIP_SUCCEEDED);
    assert(bigip_links_count(links) == 1);
    assert(strcmp(bigip_key_name(bigip_links_key_at(links, 0)), bigip_key_name(pool)) == 0);
    bigip_links_free(links);

    assert(bigip_view_check_field(view, pool, "description", &error) == BIGIP_SUCCEEDED);
    check_failure(bigip_view_check_field(view, pool, "monitor", &error), &error,
                  "bigip.view.not-provided");

    const bigip_key *none = server;
    check_failure(bigip_view_declared(view, 1, &none, &error), &error, "bigip.declared.kind");
    assert(none == NULL);
    check_failure(bigip_view_declared(view, 3, &none, &error), &error, "bigip.c.argument");
    bigip_view_free(view);

    check_failure(bigip_declared_view("east-a", "{}", &view, &error), &error,
                  "bigip.declared.document");
    assert(view == NULL);
    return 0;
}
