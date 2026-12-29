// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <assert.h>
#include <stdlib.h>
#include <string.h>

static void check_protocol_error(const uint8_t *request, size_t length, const char *code) {
    char *reply = NULL;
    bigip_error *error = NULL;
    assert(bigip_protocol_invoke(request, length, &reply, &error) == BIGIP_SUCCEEDED);
    assert(error == NULL && reply != NULL && strstr(reply, code) != NULL);
    bigip_text_free(reply);
}

int main(void) {
    static const char request[] =
        "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}";
    char *reply = NULL;
    assert(bigip_invoke(NULL, request, &reply) == BIGIP_OK);
    assert(reply != NULL && strstr(reply, "\"result\":") != NULL);
    assert(reply[strlen(reply) - 1] == '\n');
    bigip_free(reply);

    bigip_error *error = NULL;
    assert(bigip_protocol_invoke((const uint8_t *)request, sizeof request - 1, &reply, &error) == BIGIP_SUCCEEDED);
    assert(error == NULL && reply != NULL && strstr(reply, "\"result\":") != NULL);
    bigip_text_free(reply);

    // Supplying the terminating NUL as a byte must invalidate the complete request.
    check_protocol_error((const uint8_t *)request, sizeof request, "bigip.protocol.invalid-request");
    const uint8_t invalid_utf8[] = {0xff};
    check_protocol_error(invalid_utf8, sizeof invalid_utf8, "bigip.protocol.invalid-request");
    check_protocol_error(NULL, 0, "bigip.protocol.invalid-request");

    const size_t oversized_length = 16 * 1024 * 1024 + 1;
    uint8_t *oversized = calloc(oversized_length, 1);
    assert(oversized != NULL);
    check_protocol_error(oversized, oversized_length, "bigip.protocol.too-large");
    free(oversized);

    reply = NULL;
    assert(bigip_protocol_invoke(NULL, 1, &reply, &error) == BIGIP_FAILED);
    assert(reply == NULL && error != NULL && strcmp(bigip_error_code(error), "bigip.c.argument") == 0);
    bigip_error_free(error);
}
