// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "bigip.h"

#include <stdlib.h>
#include <string.h>

enum { RESPONSE_LIMIT = 64 * 1024 * 1024 };

bigip_status bigip_invoke(const char *executable, const char *request, char **response) {
    if (response == NULL) return BIGIP_INVALID_ARGUMENT;
    *response = NULL;
    if (request == NULL || (executable != NULL && *executable != '\0')) return BIGIP_INVALID_ARGUMENT;

    char *reply = NULL;
    bigip_error *error = NULL;
    if (bigip_driver_invoke(NULL, NULL, request, NULL, &reply, &error) != BIGIP_SUCCEEDED) {
        const char *code = bigip_error_code(error);
        const bigip_status status = code != NULL && strcmp(code, "bigip.c.argument") == 0
            ? BIGIP_INVALID_ARGUMENT : BIGIP_OUTPUT_ERROR;
        bigip_error_free(error);
        return status;
    }

    // Preserve the original line ending and the allocator used by bigip_free().
    const size_t length = reply == NULL ? 0 : strlen(reply);
    char *line = length != 0 && length < RESPONSE_LIMIT ? malloc(length + 2) : NULL;
    if (line != NULL) {
        memcpy(line, reply, length);
        line[length] = '\n';
        line[length + 1] = '\0';
    }
    bigip_text_free(reply);
    *response = line;
    return line != NULL ? BIGIP_OK : BIGIP_OUTPUT_ERROR;
}

void bigip_free(char *response) { free(response); }
