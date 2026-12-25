// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "c/bigip/as3.h"

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static char *file(const char *folder, const char *name) {
    char path[1024];
    snprintf(path, sizeof path, "%s/%s", folder, name);
    FILE *in = fopen(path, "rb");
    assert(in && fseek(in, 0, SEEK_END) == 0);
    const long size = ftell(in);
    rewind(in);
    char *text = calloc((size_t)size + 1, 1);
    assert(text && fread(text, 1, (size_t)size, in) == (size_t)size);
    fclose(in);
    return text;
}

/* Answers from a line of replies.tsv: the method, the path, the status and the body. */
static bool reply(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    char wanted[1024];
    const int path = (int)strcspn(request->target, "?");
    const int length = snprintf(wanted, sizeof wanted, "%s\t%.*s\t", request->method, path, request->target);
    for (const char *line = context; *line; line += strcspn(line, "\n") + 1) {
        if (strncmp(line, wanted, (size_t)length) != 0) continue;
        const char *body = strchr(line + length, '\t') + 1;
        return bigip_rest_answer_set_status(answer, (uint16_t)atoi(line + length)) &&
               bigip_rest_answer_add_body(answer, body, strcspn(body, "\n"));
    }
    fprintf(stderr, "no reply for %s %s\n", request->method, request->target);
    return false;
}

static bigip_device *open_device(char *replies) {
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    bigip_adaptor *adaptor = NULL;
    bigip_device *device = NULL;
    const bigip_exchange *exchange = bigip_exchange_new(reply, replies, NULL, NULL);
    bigip_drivers *drivers = bigip_drivers_new();
    assert(bigip_connection_exchange(exchange, &connection, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_rest(connection, &driver, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_drivers_add(drivers, "edge", driver, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_adaptor_open(drivers, NULL, NULL, &adaptor, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_adaptor_device(adaptor, "edge", &device, NULL) == BIGIP_SUCCEEDED);
    bigip_adaptor_free(adaptor);
    bigip_drivers_free(drivers);
    bigip_driver_free(driver);
    bigip_connection_free(connection);
    bigip_exchange_free(exchange);
    return device;
}

static void expect_code(bigip_error *error, const char *code) {
    assert(error && strcmp(bigip_error_code(error), code) == 0);
    bigip_error_free(error);
}

static void compare(bigip_transaction *change, const char *expected) {
    bigip_error *error = NULL;
    bigip_tenant_reviews *reviews = NULL;
    assert(bigip_transaction_tenant_reviews(change, &reviews, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_tenant_reviews_count(reviews) == 0 && !bigip_tenant_reviews_at(reviews, 0));
    bigip_tenant_reviews_free(reviews);
    assert(bigip_transaction_compare(change, NULL, &error) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_tenant_reviews(change, &reviews, NULL) == BIGIP_SUCCEEDED);
    const bigip_tenant_review *review = bigip_tenant_reviews_at(reviews, 0);
    assert(strcmp(review->tenant, "Shop") == 0 && strcmp(review->version, "3.56.0-10") == 0);
    assert(!review->lock_key && review->change_count == 1 && review->drift_count == 0);
    const bigip_tenant_change *made = review->changes;
    assert(strcmp(made->effect, "create") == 0 && strcmp(made->kind, "ltm/pool") == 0);
    assert(strcmp(made->path, "/Shop/A1/web") == 0 && made->property_count == 0 && !made->only_secrets);
    assert(strstr(bigip_tenant_reviews_json(reviews), "\"tenant\":\"Shop\""));
    bigip_tenant_reviews_free(reviews);

    /* No lab record permits a deployment. */
    bigip_preview *preview = NULL;
    assert(bigip_transaction_qualify(change, NULL, &preview, &error) == BIGIP_FAILED);
    assert(strstr(bigip_error_message(error), expected));
    expect_code(error, "bigip.qualify.capability");
    bigip_transaction_free(change);
}

int main(int argc, char **argv) {
    assert(argc == 2);
    char *replies = file(argv[1], "replies.tsv");
    char *declaration = file(argv[1], "declaration.json");
    char *request = file(argv[1], "render.json");
    bigip_device *device = open_device(replies);
    bigip_transaction *change = NULL;
    bigip_error *error = NULL;

    assert(bigip_device_as3_workload(device, declaration, "Shop", "payments", NULL, &change, NULL) == BIGIP_SUCCEEDED);
    compare(change, "deploy@3.56.0-10");
    assert(bigip_device_as3_workload(device, "{\"a\": hidden}", "Shop", "payments", NULL, &change, &error) == BIGIP_FAILED);
    assert(change == NULL && strstr(bigip_error_message(error), "hidden") == NULL);
    expect_code(error, "bigip.c.argument");
    assert(bigip_device_as3_retirement(device, "Common", "payments", NULL, &change, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.preview.path");
    assert(bigip_device_as3_retirement(device, "Shop", "payments", NULL, &change, NULL) == BIGIP_SUCCEEDED);
    bigip_transaction_free(change);

    bigip_fast_application *application = NULL;
    assert(bigip_device_fast_render(device, request, NULL, &application, NULL) == BIGIP_SUCCEEDED);
    assert(strcmp(bigip_fast_application_template(application), "own/pool") == 0);
    assert(strcmp(bigip_fast_application_tenant(application), "Shop") == 0);
    assert(strcmp(bigip_fast_application_name(application), "A1") == 0);
    assert(strstr(bigip_fast_application_declaration(application), "\"web\""));
    assert(bigip_device_fast_workload(device, application, "payments", NULL, &change, NULL) == BIGIP_SUCCEEDED);
    bigip_fast_application_free(application);
    compare(change, "deploy-application@3.56.0-10");
    assert(bigip_device_fast_render(device, "{\"name\": \"own\"}", NULL, &application, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.fast.invalid");
    assert(bigip_device_fast_retirement(device, "Shop", "a/b", "payments", NULL, &change, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.preview.path");
    assert(bigip_device_fast_retirement(device, "Shop", "A1", "payments", NULL, &change, NULL) == BIGIP_SUCCEEDED);
    bigip_transaction_free(change);

    bigip_temporary_files *files = NULL;
    assert(bigip_run_temporary_files(NULL, NULL, &files, &error) == BIGIP_FAILED && files == NULL);
    expect_code(error, "bigip.c.argument");
    bigip_device_free(device);
    free(request);
    free(declaration);
    free(replies);
    puts("as3: ok");
    return 0;
}
