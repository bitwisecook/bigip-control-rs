// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Send requests of the binding protocol to the bigip-control-bridge program, and show the replies.
//
// Each argument is a file with one JSON request. The program does not connect to a device.
//
//   ./layers request.json

#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>

// Reads one request from its file, sends it, and shows the reply.
static int run_request(const char *path) {
    FILE *file = fopen(path, "rb");
    if (!file) {
        perror(path);
        return 1;
    }
    if (fseek(file, 0, SEEK_END) != 0) {
        fclose(file);
        return 1;
    }
    long length = ftell(file);
    if (length < 0 || length > 16 * 1024 * 1024 || fseek(file, 0, SEEK_SET) != 0) {
        fclose(file);
        return 1;
    }
    char *request = malloc((size_t)length + 1);
    if (!request) {
        fclose(file);
        return 1;
    }
    size_t size = fread(request, 1, (size_t)length, file);
    fclose(file);
    if (size != (size_t)length) {
        free(request);
        return 1;
    }
    request[size] = '\0';

    // Send the request. The reply is JSON, with a result or with an error of the request.
    char *response = NULL;
    bigip_status status = bigip_invoke(NULL, request, &response);
    free(request);
    // The bridge program did not start, or it stopped without a reply.
    if (status != BIGIP_OK) {
        fprintf(stderr, "%s: BIG-IP transport status %d\n", path, status);
        return 1;
    }
    fputs(response, stdout);
    bigip_free(response);
    return 0;
}

int main(int argc, char **argv) {
    for (int i = 1; i < argc; ++i) {
        if (run_request(argv[i]) != 0) {
            return 1;
        }
    }
    return 0;
}
